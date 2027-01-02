// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie-cfg-model`'s core CFG builder (`src/builder.rs`):
//! bodyless functions, parameter collection, local resolution, shared
//! declaration sets, Kotlin finally cutting, Java switch-expression
//! continuation, switch-block unassignment, `SwitchCoverage`, and
//! `BodyConstants`.

use std::sync::Arc;

use la_arena::Arena;
use rustc_hash::{FxHashMap, FxHashSet};
use smallvec::SmallVec;
use smol_str::SmolStr;
use vlie_cfg_model::builder::{cfg, cfg_with_flow};
use vlie_cfg_model::cfg::{BasicBlockId, Cfg, CfgOp, SwitchCoverage, Terminator};
use vlie_cfg_model::{
    definite_assignment, definite_assignment_with_lambdas, never_run_exprs, reachable_blocks,
    unreachable_code,
};
use vlie_hir_queries::flow::{FlowSkeleton, flow_skeleton};
use vlie_hir_queries::{
    Binding, BindingId, Body, BodyOwner, BodyScopes, BodyWithSourceMap, Expr, ExprId,
    InferenceResult, Pat, Path, ScopeData, ScopeKind, Stmt, TypedFlow, file_functions,
    function_body,
};
use vlie_item_tree::queries::item_tree;
use vlie_name_resolution::constant::{BodyConstants, body_constants};
use vlie_salsa::TestDb;

use crate::support::{
    binding_named, java_cfg, java_cfg_with, kotlin_cfg_default, with_java, with_java_skeleton,
    with_kotlin_skeleton,
};

fn all_ops<'db>(graph: &Cfg<'db>) -> Vec<CfgOp<'db>> {
    graph
        .blocks
        .iter()
        .flat_map(|(_, b)| b.ops.iter().copied())
        .collect()
}

fn has_vacuous(graph: &Cfg<'_>) -> bool {
    graph
        .blocks
        .iter()
        .any(|(_, b)| b.ops.contains(&CfgOp::Vacuous))
}

fn block_with_op<'db>(graph: &Cfg<'db>, pred: impl Fn(&CfgOp<'db>) -> bool) -> BasicBlockId<'db> {
    graph
        .blocks
        .iter()
        .find_map(|(id, b)| b.ops.iter().any(&pred).then_some(id))
        .expect("expected matching CfgOp in graph")
}

fn find_expr<'db>(bwsm: &BodyWithSourceMap<'db>, pred: impl Fn(&Expr<'db>) -> bool) -> ExprId<'db> {
    bwsm.body
        .exprs
        .iter()
        .find_map(|(id, e)| pred(e).then_some(id))
        .expect("expected matching expression in body")
}

fn switch_blocks<'db>(graph: &Cfg<'db>) -> Vec<(BasicBlockId<'db>, Option<BasicBlockId<'db>>)> {
    graph
        .blocks
        .iter()
        .filter_map(|(id, b)| match b.terminator {
            Terminator::Switch { default, .. } => Some((id, default)),
            _ => None,
        })
        .collect()
}

fn sorted_param_indices<'db>(
    graph: &Cfg<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    names: &[&str],
) -> Vec<usize> {
    let mut indices: Vec<usize> = names
        .iter()
        .map(|name| graph.local_idx(binding_named(bwsm, name)).unwrap())
        .collect();
    indices.sort_unstable();
    indices
}

fn assert_trivial_bodyless<'db>(
    graph: &Cfg<'db>,
    bwsm: &BodyWithSourceMap<'db>,
    params: &[&str],
    case: &str,
) {
    assert!(bwsm.body.body_expr.is_none(), "case `{case}` bodyless");
    assert_eq!(graph.blocks.len(), 2, "case `{case}` block count");
    assert_eq!(
        graph.blocks[graph.entry].terminator,
        Terminator::Goto(graph.exit),
        "case `{case}` entry -> exit"
    );
    assert!(
        graph.blocks[graph.entry].ops.is_empty(),
        "case `{case}` entry ops"
    );
    assert_eq!(
        graph.blocks[graph.exit].terminator,
        Terminator::Unreachable,
        "case `{case}` exit terminator"
    );
    assert!(graph.completes_normally(), "case `{case}` completes");
    assert!(graph.reaches_body_end(), "case `{case}` reaches end");
    assert_eq!(
        graph.params.as_ref(),
        sorted_param_indices(graph, bwsm, params).as_slice(),
        "case `{case}` params"
    );
}

fn java_exhaustive_cfg<'db>(
    bwsm: &BodyWithSourceMap<'db>,
    skeleton: &FlowSkeleton<'db>,
    sw: ExprId<'db>,
    uncovered: bool,
) -> Cfg<'db> {
    let infer = InferenceResult::empty().with_match_flow(Vec::new(), vec![sw]);
    let switches = SwitchCoverage {
        expected_exhaustive: FxHashSet::from_iter([sw]),
        uncovered_groups: if uncovered {
            FxHashSet::from_iter([sw])
        } else {
            FxHashSet::default()
        },
    };
    cfg_with_flow(
        &bwsm.body,
        &bwsm.scopes,
        &BodyConstants::default(),
        &switches,
        TypedFlow::new(skeleton, &infer),
    )
}

fn with_java_constants<R>(
    src: &str,
    name: &str,
    f: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, &BodyConstants<'db>) -> R,
) -> R {
    let (mut db, sf) = TestDb::single_java(src);
    db.seal_workspace();
    let tree = item_tree(db.db(), sf);
    let func = file_functions(db.db(), sf)
        .into_iter()
        .find(|&f| {
            f.function_item(db.db(), tree)
                .is_some_and(|item| item.name.as_str() == name)
        })
        .unwrap_or_else(|| panic!("Java function `{name}` not found"));
    f(
        &function_body(db.db(), func),
        &body_constants(db.db(), func),
    )
}

fn with_kotlin_owner<R>(
    src: &str,
    pred: impl Fn(BodyOwner) -> bool,
    f: impl for<'db> FnOnce(&BodyWithSourceMap<'db>, &FlowSkeleton<'db>) -> R,
) -> R {
    let (mut db, sf) = TestDb::single_kotlin(src);
    db.seal_workspace();
    let func = file_functions(db.db(), sf)
        .into_iter()
        .find(|&f| pred(f.owner(db.db())))
        .expect("matching Kotlin body owner not found");
    f(&function_body(db.db(), func), &flow_skeleton(db.db(), func))
}

struct LocalOfFixture {
    body: Body<'static>,
    scopes: BodyScopes<'static>,
    local: BindingId<'static>,
    local_ref: ExprId<'static>,
    single_local: ExprId<'static>,
    single_unresolved: ExprId<'static>,
    multi_segment: ExprId<'static>,
}

fn build_local_of_fixture() -> LocalOfFixture {
    let mut body = Body::default();
    let local = body.bindings.alloc(Binding {
        name: SmolStr::new_inline("x"),
        is_mutable: false,
        annotations: Box::new([]),
    });
    body.params = Box::new([body.pats.alloc(Pat::Bind {
        binding: local,
        subpat: None,
    })]);
    let path = |segs: &[&str]| {
        Expr::Path(Path {
            segments: segs.iter().copied().map(SmolStr::new).collect(),
        })
    };
    let local_ref = body.exprs.alloc(Expr::LocalRef(local));
    let single_local = body.exprs.alloc(path(&["x"]));
    let single_unresolved = body.exprs.alloc(path(&["unknownGlobal"]));
    let multi_segment = body.exprs.alloc(path(&["x", "field"]));
    let stmts = [local_ref, single_local, single_unresolved, multi_segment]
        .map(|e| body.stmts.alloc(Stmt::Expr(e)));
    let root_expr = body.exprs.alloc(Expr::Block {
        stmts: Box::new(stmts),
        tail: None,
        label: None,
    });
    body.body_expr = Some(root_expr);

    let mut scope_arena = Arena::new();
    let root_scope = scope_arena.alloc(ScopeData {
        parent: None,
        kind: ScopeKind::Function,
        bindings: SmallVec::from_slice(&[local]),
        declaration_continuation: false,
        introduced_by: None,
    });
    let expr_scopes: FxHashMap<_, _> = [
        local_ref,
        single_local,
        single_unresolved,
        multi_segment,
        root_expr,
    ]
    .into_iter()
    .map(|id| (id, root_scope))
    .collect();
    let scopes = BodyScopes::new(
        scope_arena,
        expr_scopes,
        FxHashMap::default(),
        root_scope,
        &body.bindings,
    );
    LocalOfFixture {
        body,
        scopes,
        local,
        local_ref,
        single_local,
        single_unresolved,
        multi_segment,
    }
}

#[test]
fn bodyless_java_and_kotlin_methods_produce_trivial_entry_to_exit_cfg() {
    let java_cases = [
        (
            "abstract_method",
            "abstract class A { abstract void f(int a, String b); }",
            "f",
            &["a", "b"][..],
        ),
        (
            "interface_method",
            "interface I { int compute(int x, long y); }",
            "compute",
            &["x", "y"][..],
        ),
    ];
    for (case, src, name, params) in java_cases {
        with_java(src, name, |bwsm| {
            assert_trivial_bodyless(&java_cfg(bwsm), bwsm, params, case);
        });
    }
    let kt_src = "abstract class A { abstract fun f(a: Int, b: String) }";
    with_kotlin_skeleton(kt_src, "f", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert_trivial_bodyless(&graph, bwsm, &["a", "b"], "kt_abstract");
    });
}

#[test]
fn regular_parameters_are_collected_sorted_without_body_locals() {
    let java_cases = [
        (
            "single_param",
            "class C { int f(int p) { int local = p; return local; } }",
            &["p"][..],
        ),
        (
            "three_params",
            "class C { int f(int a, long b, String c) { int z = a; return z; } }",
            &["a", "b", "c"][..],
        ),
    ];
    for (case, src, names) in java_cases {
        with_java(src, "f", |bwsm| {
            let graph = java_cfg(bwsm);
            assert_eq!(
                graph.params.as_ref(),
                sorted_param_indices(&graph, bwsm, names).as_slice(),
                "case `{case}` parameter indices"
            );
            assert!(
                definite_assignment(&graph).errors.is_empty(),
                "case `{case}` DA"
            );
        });
    }
}

#[test]
fn kotlin_function_and_local_function_context_params_collected_into_own_params() {
    let top_src = "context(ctx: Int, tag: String) fun f(x: Int): Int { val c = ctx + x; return c }";
    with_kotlin_skeleton(top_src, "f", |bwsm, skeleton| {
        assert_eq!(bwsm.body.context_params.len(), 2);
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert_eq!(
            graph.params.as_ref(),
            sorted_param_indices(&graph, bwsm, &["ctx", "tag", "x"]).as_slice()
        );
        assert!(definite_assignment(&graph).errors.is_empty());
    });

    let local_src = concat!(
        "fun outer(a: Int): Int { ",
        "context(ctx: Int) fun inner(p: Int): Int { return ctx + p + a }; return a }"
    );
    with_kotlin_skeleton(local_src, "outer", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        assert_eq!(graph.nested.len(), 1);
        assert_eq!(
            graph.params.as_ref(),
            sorted_param_indices(&graph, bwsm, &["a"]).as_slice()
        );
        let inner = &graph.nested[0].graph;
        assert!(inner.lambda_body);
        assert_eq!(
            inner.params.as_ref(),
            sorted_param_indices(inner, bwsm, &["ctx", "p"]).as_slice()
        );
        assert!(definite_assignment_with_lambdas(&graph).errors.is_empty());
    });
}

#[test]
fn kotlin_property_accessor_backing_field_in_root_params_not_nested_lambda() {
    let src = r#"
class Box {
    var count: Int = 0
        get() { val c = { field }; return field }
        set(value) { val c = { field }; field = value }
}
"#;
    for setter in [false, true] {
        let is_accessor =
            move |owner| matches!(owner, BodyOwner::Accessor { setter: s, .. } if s == setter);
        with_kotlin_owner(src, is_accessor, |bwsm, skeleton| {
            let field_b = bwsm
                .body
                .backing_field
                .unwrap_or_else(|| panic!("accessor (setter={setter}) missing backing_field"));
            let graph = kotlin_cfg_default(bwsm, skeleton);
            let field_idx = graph.local_idx(field_b).unwrap();
            assert!(
                graph.params.contains(&field_idx),
                "accessor (setter={setter}) root params must include backing_field"
            );
            assert_eq!(graph.nested.len(), 1, "accessor (setter={setter}) nested");
            let nested = &graph.nested[0].graph;
            assert!(nested.lambda_body);
            assert!(
                !nested.params.contains(&field_idx),
                "accessor (setter={setter}) nested lambda must exclude backing_field"
            );
            if setter {
                let value_idx = graph.local_idx(binding_named(bwsm, "value")).unwrap();
                assert!(graph.params.contains(&value_idx));
                assert!(!nested.params.contains(&value_idx));
            }
        });
    }
}

#[test]
fn local_of_resolves_local_ref_and_single_segment_path_but_not_unresolved_or_multi_segment() {
    let fx = build_local_of_fixture();
    let graph = cfg(
        &fx.body,
        &fx.scopes,
        &BodyConstants::default(),
        &SwitchCoverage::default(),
    );
    let ops = all_ops(&graph);
    let has_read = |expr| {
        ops.iter()
            .any(|op| matches!(op, CfgOp::Read(_, e) if *e == expr))
    };
    assert!(ops.contains(&CfgOp::Read(fx.local, fx.local_ref)));
    assert!(ops.contains(&CfgOp::Read(fx.local, fx.single_local)));
    assert!(ops.contains(&CfgOp::Expr(fx.single_unresolved)));
    assert!(!has_read(fx.single_unresolved));
    assert!(ops.contains(&CfgOp::Expr(fx.multi_segment)));
    assert!(!has_read(fx.multi_segment));

    let java_src = concat!(
        "class C { int f(int local) { ",
        "int a = local; int b = unresolvedGlobal; int c = holder.field; ",
        "return a + b + c; } }"
    );
    with_java(java_src, "f", |bwsm| {
        let java_ops = all_ops(&java_cfg(bwsm));
        let local_b = binding_named(bwsm, "local");
        assert!(
            java_ops
                .iter()
                .any(|op| matches!(op, CfgOp::Read(b, _) if *b == local_b))
        );
        let unresolved = bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, e)| match e {
                Expr::Path(p) if p.segments.as_ref() == ["unresolvedGlobal"] => Some(id),
                _ => None,
            })
            .expect("unresolvedGlobal path must exist");
        assert!(java_ops.contains(&CfgOp::Expr(unresolved)));
        assert!(
            !java_ops
                .iter()
                .any(|op| matches!(op, CfgOp::Read(_, e) if *e == unresolved))
        );
    });
}

#[test]
fn kotlin_local_function_name_is_not_treated_as_local_variable_read() {
    let bare_ref = "fun f(): Int { fun helper(): Int = 1; val ref = helper; return 0 }";
    with_kotlin_skeleton(bare_ref, "f", |bwsm, skeleton| {
        let helper_b = binding_named(bwsm, "helper");
        assert!(bwsm.source_map.is_kotlin_local_function(helper_b));
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let ops = all_ops(&graph);
        assert!(
            !ops.iter()
                .any(|op| matches!(op, CfgOp::Read(b, _) if *b == helper_b))
        );
        assert!(definite_assignment(&graph).errors.is_empty());
    });

    let shadowed = "fun g(helper: Int): Int { fun helper(): Int = 1; return helper }";
    with_kotlin_skeleton(shadowed, "g", |bwsm, skeleton| {
        let find_helper = |is_fn: bool| {
            bwsm.body
                .bindings
                .iter()
                .find_map(|(id, b)| {
                    (b.name == "helper" && bwsm.source_map.is_kotlin_local_function(id) == is_fn)
                        .then_some(id)
                })
                .expect("expected `helper` binding")
        };
        let (param_b, fn_b) = (find_helper(false), find_helper(true));
        let ops = all_ops(&kotlin_cfg_default(bwsm, skeleton));
        assert!(
            ops.iter()
                .any(|op| matches!(op, CfgOp::Read(b, _) if *b == param_b))
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, CfgOp::Read(b, _) if *b == fn_b))
        );
    });
}

#[test]
fn kotlin_class_init_resolves_property_only_for_unqualified_this_and_matching_qualifier() {
    let src = r#"
class C {
    var prop: Int
    init {
        prop = 1; val a = prop
        this.prop = 2; this@C.prop = 3; this@Other.prop = 4
        val lam = { prop = 5; this.prop = 6; val r = prop }
    }
}
"#;
    with_kotlin_owner(
        src,
        |o| o == BodyOwner::ClassInit,
        |bwsm, skeleton| {
            assert_eq!(bwsm.body.initialized_class.as_deref(), Some("C"));
            let prop_b = bwsm
                .body
                .property_named("prop")
                .expect("class_init must track `prop`");
            let graph = kotlin_cfg_default(bwsm, skeleton);
            let root_ops = all_ops(&graph);

            let writes = root_ops
                .iter()
                .filter(|op| matches!(op, CfgOp::Write(b, _) if *b == prop_b))
                .count();
            assert_eq!(writes, 3, "prop, this.prop, and this@C.prop write `prop`");
            assert!(
                root_ops
                    .iter()
                    .any(|op| matches!(op, CfgOp::Read(b, _) if *b == prop_b))
            );
            let root_stores = root_ops
                .iter()
                .filter(|op| matches!(op, CfgOp::Store(_)))
                .count();
            assert_eq!(root_stores, 1, "this@Other.prop = 4 lowers as Store");

            assert_eq!(graph.nested.len(), 1);
            let lam = &graph.nested[0].graph;
            assert!(lam.lambda_body);
            let lam_ops = all_ops(lam);
            assert!(
                !lam_ops
                    .iter()
                    .any(|op| matches!(op, CfgOp::Write(b, _) | CfgOp::Read(b, _) if *b == prop_b)),
                "lambda inside class_init must not resolve property under construction"
            );
            let lam_stores = lam_ops
                .iter()
                .filter(|op| matches!(op, CfgOp::Store(_)))
                .count();
            assert_eq!(lam_stores, 2);
        },
    );
}

#[test]
fn share_declared_with_value_shares_identical_set_across_root_and_nested_lambdas() {
    let src = r#"
fun outer() {
    val rootInit = 1; val rootBlank: Int
    val first = {
        val midInit = 2; val midBlank: Int
        val second = { val leafInit = 3; val leafBlank: Int }
    }
}
"#;
    with_kotlin_skeleton(src, "outer", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let mid = &graph.nested[0].graph;
        let leaf = &mid.nested[0].graph;
        assert!(Arc::ptr_eq(
            &graph.declared_with_value,
            &mid.declared_with_value
        ));
        assert!(Arc::ptr_eq(
            &graph.declared_with_value,
            &leaf.declared_with_value
        ));

        for name in ["rootInit", "first", "midInit", "second", "leafInit"] {
            assert!(
                graph
                    .declared_with_value
                    .contains(&binding_named(bwsm, name)),
                "initialized `{name}` must be in declared_with_value"
            );
        }
        for name in ["rootBlank", "midBlank", "leafBlank"] {
            assert!(
                !graph
                    .declared_with_value
                    .contains(&binding_named(bwsm, name)),
                "blank `{name}` must not be in declared_with_value"
            );
        }
    });
}

#[test]
fn kotlin_cut_uncompleted_finally_disconnects_normal_finally_from_continuation() {
    let src = "fun f(): Int { val x: Int; try { return 1 } finally { val z = 0 }; return x }";
    with_kotlin_skeleton(src, "f", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let x_b = binding_named(bwsm, "x");
        let read_blk = block_with_op(&graph, |op| matches!(op, CfgOp::Read(b, _) if *b == x_b));
        assert!(!reachable_blocks(&graph).contains(&read_blk));
        assert!(graph.predecessors(read_blk).is_empty());
        assert!(graph.dead_predecessors(read_blk).is_empty());
        assert!(definite_assignment(&graph).errors.is_empty());
    });

    let write_src =
        "fun g(): Int { var x: Int; try { return 1 } finally { x = 1 }; val y = x; return y }";
    with_kotlin_skeleton(write_src, "g", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let reachable = reachable_blocks(&graph);
        let (x_b, y_b) = (binding_named(bwsm, "x"), binding_named(bwsm, "y"));
        let y_blk = block_with_op(&graph, |op| matches!(op, CfgOp::Declare(b) if *b == y_b));
        assert!(!reachable.contains(&y_blk));
        assert!(graph.predecessors(y_blk).is_empty());
        let cut_normal = graph.blocks.iter().any(|(id, b)| {
            id != graph.exit
                && !reachable.contains(&id)
                && b.terminator == Terminator::Unreachable
                && b.ops
                    .iter()
                    .any(|op| matches!(op, CfgOp::Write(v, _) if *v == x_b))
        });
        assert!(cut_normal, "normal finally end must be cut to Unreachable");
    });
}

#[test]
fn kotlin_completing_try_keeps_normal_finally_wired_to_continuation() {
    let unassigned = concat!(
        "fun f(flag: Boolean): Int { val x: Int; ",
        "try { if (flag) return 1 } finally { val z = 0 }; return x }"
    );
    with_kotlin_skeleton(unassigned, "f", |bwsm, skeleton| {
        let graph = kotlin_cfg_default(bwsm, skeleton);
        let x_b = binding_named(bwsm, "x");
        let read_blk = block_with_op(&graph, |op| matches!(op, CfgOp::Read(b, _) if *b == x_b));
        assert!(reachable_blocks(&graph).contains(&read_blk));
        let da = definite_assignment(&graph);
        assert_eq!(da.errors.len(), 1);
        assert_eq!(da.errors[0].binding, x_b);
    });

    let assigned = concat!(
        "fun g(flag: Boolean): Int { val x: Int; ",
        "try { if (flag) return 1 } finally { x = 42 }; return x }"
    );
    with_kotlin_skeleton(assigned, "g", |bwsm, skeleton| {
        assert!(
            definite_assignment(&kotlin_cfg_default(bwsm, skeleton))
                .errors
                .is_empty()
        );
    });
}

#[test]
fn java_switch_expression_all_abrupt_arms_adds_vacuous_default_edge() {
    let cases = [
        (
            "all_throw",
            concat!(
                "class C { int f(int n) { int x; int r = switch (n) { ",
                "case 1 -> throw new RuntimeException(); ",
                "default -> throw new RuntimeException(); }; return x; } }"
            ),
        ),
        (
            "all_infinite_loops",
            concat!(
                "class C { int f(int n) { int x; int r = switch (n) { ",
                "case 1 -> { while (true) {} } ",
                "default -> { while (true) {} } }; return x; } }"
            ),
        ),
    ];
    for (case, src) in cases {
        with_java(src, "f", |bwsm| {
            let graph = java_cfg(bwsm);
            let switches = switch_blocks(&graph);
            assert_eq!(switches.len(), 1, "case `{case}` switch count");
            let vac = switches[0]
                .1
                .unwrap_or_else(|| panic!("case `{case}` missing default"));
            assert!(
                graph.blocks[vac].ops.contains(&CfgOp::Vacuous),
                "case `{case}` vacuous"
            );
            let ret = find_expr(bwsm, |e| matches!(e, Expr::Return { .. }));
            assert!(
                reachable_blocks(&graph).contains(&graph.expr_block_map[&ret]),
                "case `{case}` post-switch code must stay reachable"
            );
            assert!(
                definite_assignment(&graph).errors.is_empty(),
                "case `{case}` vacuous DA"
            );
            assert!(
                never_run_exprs(&graph).contains(&ret),
                "case `{case}` never_run_exprs"
            );
        });
    }
}

#[test]
fn java_nested_switch_expressions_propagate_inner_vacuous_edge_to_outer_join() {
    let nested = concat!(
        "class C { int f(int a, int b) { int x; int r = switch (a) { ",
        "default -> switch (b) { default -> throw new RuntimeException(); }; ",
        "}; return x; } }"
    );
    with_java(nested, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let ret = find_expr(bwsm, |e| matches!(e, Expr::Return { .. }));
        assert!(reachable_blocks(&graph).contains(&graph.expr_block_map[&ret]));
        assert!(definite_assignment(&graph).errors.is_empty());

        let vacuous = graph
            .blocks
            .iter()
            .filter(|(_, b)| b.ops.contains(&CfgOp::Vacuous))
            .count();
        assert_eq!(vacuous, 1, "inner vacuous edge reaches outer join");
        let switches = switch_blocks(&graph);
        assert_eq!(switches.len(), 2);
        assert_eq!(switches.iter().filter(|(_, d)| d.is_some()).count(), 1);
    });

    let normal = concat!(
        "class C { int g(int n) { int r = switch (n) { ",
        "case 1 -> 10; default -> throw new RuntimeException(); }; return r; } }"
    );
    with_java(normal, "g", |bwsm| {
        assert!(!has_vacuous(&java_cfg(bwsm)));
    });
}

#[test]
fn java_switch_statement_emits_unassign_for_block_declared_locals_but_kotlin_when_does_not() {
    let java_src = concat!(
        "class C { void f(int n, boolean c) { while (c) { switch (n) { ",
        "case 1: int local = 1; break; case 2: int read = local; break; } } } }"
    );
    with_java(java_src, "f", |bwsm| {
        let graph = java_cfg(bwsm);
        let local_b = binding_named(bwsm, "local");
        let dispatch = switch_blocks(&graph)[0].0;
        assert!(
            graph.blocks[dispatch]
                .ops
                .contains(&CfgOp::Unassign(local_b))
        );
        assert!(
            definite_assignment(&graph)
                .errors
                .iter()
                .any(|e| e.binding == local_b)
        );
    });

    let kotlin_src = "fun f(n: Int) { when (n) { 1 -> { val local = 1 }; 2 -> {} } }";
    with_kotlin_skeleton(kotlin_src, "f", |bwsm, skeleton| {
        let ops = all_ops(&kotlin_cfg_default(bwsm, skeleton));
        assert!(!ops.iter().any(|op| matches!(op, CfgOp::Unassign(_))));
    });
}

#[test]
fn cfg_with_flow_expected_exhaustive_suppresses_java_switch_miss_edge() {
    let src = concat!(
        "class C { int f(int n) { int x; switch (n) { ",
        "case 1: x = 1; break; case 2: x = 2; break; } return x; } }"
    );
    with_java_skeleton(src, "f", |bwsm, skeleton| {
        let sw = find_expr(bwsm, |e| matches!(e, Expr::Match { .. }));
        let x_b = binding_named(bwsm, "x");
        let default_graph = java_cfg(bwsm);
        assert!(switch_blocks(&default_graph)[0].1.is_some());
        assert!(
            definite_assignment(&default_graph)
                .errors
                .iter()
                .any(|e| e.binding == x_b)
        );

        let exhaustive = java_exhaustive_cfg(bwsm, skeleton, sw, false);
        assert!(switch_blocks(&exhaustive)[0].1.is_none());
        assert!(definite_assignment(&exhaustive).errors.is_empty());
    });
}

#[test]
fn cfg_with_flow_uncovered_groups_inserts_vacuous_edge_after_last_switch_group() {
    let src = concat!(
        "class C { int f(int n) { int x; int r = switch (n) { ",
        "case 1: x = 1; yield 10; case 2: int unused = 0; }; return x; } }"
    );
    with_java_skeleton(src, "f", |bwsm, skeleton| {
        let sw = find_expr(bwsm, |e| matches!(e, Expr::Match { .. }));
        let x_b = binding_named(bwsm, "x");
        let without = java_exhaustive_cfg(bwsm, skeleton, sw, false);
        assert!(!has_vacuous(&without));
        assert!(
            definite_assignment(&without)
                .errors
                .iter()
                .any(|e| e.binding == x_b)
        );

        let with = java_exhaustive_cfg(bwsm, skeleton, sw, true);
        assert!(has_vacuous(&with));
        assert!(definite_assignment(&with).errors.is_empty());
    });
}

#[test]
fn body_constants_folds_constant_conditions_whereas_empty_constants_does_not() {
    let if_src =
        "class C { int f() { final boolean FLAG = true; int x; if (FLAG) { x = 1; } return x; } }";
    with_java_constants(if_src, "f", |bwsm, constants| {
        let empty = java_cfg(bwsm);
        assert!(!has_vacuous(&empty));
        assert_eq!(definite_assignment(&empty).errors.len(), 1);
        let folded = java_cfg_with(bwsm, constants, &SwitchCoverage::default());
        assert!(has_vacuous(&folded));
        assert!(definite_assignment(&folded).errors.is_empty());
    });

    let loop_cases = [
        (
            "while_const_true",
            "class C { int g() { final boolean ALWAYS = true; while (ALWAYS) {} return 1; } }",
            false,
        ),
        (
            "while_const_false",
            concat!(
                "class C { int g() { final boolean NEVER = false; ",
                "while (NEVER) { int d = 1; } return 1; } }"
            ),
            true,
        ),
    ];
    for (case, src, ret_reachable_with_constants) in loop_cases {
        with_java_constants(src, "g", |bwsm, constants| {
            let ret = find_expr(bwsm, |e| matches!(e, Expr::Return { .. }));
            assert!(
                unreachable_code(&java_cfg(bwsm)).exprs.is_empty(),
                "case `{case}` without BodyConstants keeps all code reachable"
            );
            let folded = java_cfg_with(bwsm, constants, &SwitchCoverage::default());
            assert!(
                !unreachable_code(&folded).exprs.is_empty(),
                "case `{case}` folds"
            );
            assert_eq!(
                reachable_blocks(&folded).contains(&folded.expr_block_map[&ret]),
                ret_reachable_with_constants,
                "case `{case}` return reachability mismatch"
            );
        });
    }
}
