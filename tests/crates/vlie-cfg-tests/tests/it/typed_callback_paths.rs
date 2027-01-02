// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_cfg_model::builder::KotlinInputs;
use vlie_cfg_queries::flow_body::kotlin_body_cfg;
use vlie_hir_queries::flow::flow_skeleton;
use vlie_hir_queries::{Expr, InferenceResult, function_body};

#[test]
fn materialized_callback_paths_follow_typed_stage() {
    use vlie_binary_declarations::InvocationKind;
    use vlie_cfg_queries::{CfgOp, Terminator};
    use vlie_hir_queries::{InferenceExtras, SparseMap};

    let (mut fixture, file) =
        vlie_test_mocks::TestDb::single_kotlin("fun f() { callback { 1 }; 0 }");
    fixture.seal_workspace();
    let db = fixture.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    let body = function_body(db, func);
    let skeleton = flow_skeleton(db, func);
    let lambda = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Lambda { .. }).then_some(id))
        .unwrap();
    let materialize = |kind, completes| {
        let infer = InferenceResult::new(
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            Vec::new(),
            InferenceExtras {
                lambda_invocations: SparseMap::from_entries(vec![(lambda, kind)]),
                lambda_outcomes: SparseMap::from_entries(vec![(lambda, completes)]),
                ..Default::default()
            },
        );
        kotlin_body_cfg(&body, &infer, &KotlinInputs::default(), &skeleton)
    };
    let required = materialize(Some(InvocationKind::ExactlyOnce), false);
    assert!(required.nested[0].called_in_place);
    assert!(!required.completes_normally());
    assert!(
        required
            .blocks
            .iter()
            .any(|(_, block)| block.dead_successor.is_some())
    );

    let optional = materialize(Some(InvocationKind::Optional), false);
    assert!(!optional.nested[0].called_in_place);
    assert!(optional.completes_normally());
    assert!(optional.blocks.iter().any(|(_, block)| {
        block.ops.contains(&CfgOp::Nested(0))
            && matches!(block.terminator, Terminator::Throw { .. })
    }));

    let repeated = materialize(Some(InvocationKind::AtLeastOnce), true);
    assert!(repeated.nested[0].called_in_place);
    assert!(repeated.completes_normally());
    assert!(repeated.blocks.iter().any(|(ran, block)| {
        block.ops.contains(&CfgOp::Nested(0))
            && matches!(&block.terminator, Terminator::Switch { arms, .. }
            if arms.iter().any(|&(_, target)| {
                repeated.blocks[target].terminator == Terminator::Goto(ran)
            }))
    }));
}
