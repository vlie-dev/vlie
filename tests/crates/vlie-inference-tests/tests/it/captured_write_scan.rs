// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_declaration_types::ItemLoc;
use vlie_hir_queries::flow::{FlowPoint, flow_skeleton};
use vlie_hir_queries::{Expr, HirNode, file_functions, function_body};
use vlie_salsa::TestDb;

use rowan::TextSize;
use vlie_hir_queries::{FunctionLoc, InnerClass};
use vlie_inference_context::refinements::writes::{DelayedArgument, MemberPlacement, compute_captured_mutated_locals, delayed_arguments};

fn nested_try_finally_kotlin(depth: usize) -> String {
    let mut inner = String::from("x = 1");
    for _ in 0..depth {
        inner = format!("while (c) {{ try {{ if (c) break }} finally {{ {inner} }}; break }}");
    }
    format!(
        "fun f(c: Boolean) {{\n    var x: Any? = \"\"\n    val lam = {{ x }}\n    {inner}\n}}\n"
    )
}

#[test]
fn later_writes_record_exact_routes_and_skip_on_budget_exhaustion() {
    // Shallow graph: exact context-sensitive walk records the later write.
    let shallow_src = nested_try_finally_kotlin(1);
    let (mut shallow_db, shallow_file) = TestDb::single_kotlin(&shallow_src);
    shallow_db.seal_workspace();
    let db = shallow_db.db();
    let func = file_functions(db, shallow_file)[0];
    let bwsm = function_body(db, func);
    let graph = flow_skeleton(db, func);
    let lambda = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .expect("lambda");
    let reached =
        graph.reachable_with_potential_exceptions(FlowPoint::Exit(HirNode::Expr(lambda)));
    assert!(!reached.is_budget_exhausted());
    let captured = compute_captured_mutated_locals(db, func, &bwsm);
    assert!(
        captured.has_later_writes(),
        "exact non-exhausted route must record later write"
    );

    // Deeply nested try/finally graph: budget exhaustion skips later writes
    // so infeasible context-free routes cannot emit false-positive errors.
    let deep_src = nested_try_finally_kotlin(17);
    let (mut deep_db, deep_file) = TestDb::single_kotlin(&deep_src);
    deep_db.seal_workspace();
    let db = deep_db.db();
    let func = file_functions(db, deep_file)[0];
    let bwsm = function_body(db, func);
    let graph = flow_skeleton(db, func);
    let lambda = bwsm
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .expect("lambda");
    let reached =
        graph.reachable_with_potential_exceptions(FlowPoint::Exit(HirNode::Expr(lambda)));
    assert!(
        reached.is_budget_exhausted(),
        "17-deep try/finally must exhaust reachability budget"
    );
    let captured = compute_captured_mutated_locals(db, func, &bwsm);
    assert!(
        !captured.has_later_writes(),
        "budget-exhausted closure must not record speculative later writes"
    );
}

#[test]
fn member_body_delayed_lambda_offsets_are_shifted_to_enclosing_body() {
    let (mut db, file) = TestDb::single_kotlin(
        "fun take(fn: () -> Unit, n: Int) {}\n\
         fun f() {\n\
             val prefix = \"padding before local class\"\n\
             class Local {\n\
                 fun m() {\n\
                     take({ }, 1)\n\
                 }\n\
             }\n\
         }",
    );
    db.seal_workspace();
    let db = db.db();
    let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(1), 0);
    let bwsm = vlie_hir_queries::function_body(db, func);
    let captured = compute_captured_mutated_locals(db, func, &bwsm);

    let members = vlie_hir_queries::inner_class_bodies(db, func, InnerClass::Local(0));
    let (member, member_delayed) = members
        .into_iter()
        .find_map(|member| {
            let body = vlie_hir_queries::function_body(db, member);
            let delayed = delayed_arguments(&body);
            (!delayed.is_empty()).then_some((member, delayed))
        })
        .expect("member body with delayed lambda argument");
    let placement = MemberPlacement::of(db, func, &bwsm, member).expect("member placement");
    assert!(placement.offset > TextSize::from(0));
    for arg in member_delayed {
        let shifted = DelayedArgument {
            range: arg.range + placement.offset,
            after: arg.after + placement.offset,
        };
        assert!(
            captured.delayed_arguments().contains(&shifted),
            "expected shifted delayed argument {shifted:?} in {:?}",
            captured.delayed_arguments()
        );
        assert!(
            !captured.delayed_arguments().contains(&arg),
            "unshifted member-local delayed argument {arg:?} leaked into {:?}",
            captured.delayed_arguments()
        );
    }
}
