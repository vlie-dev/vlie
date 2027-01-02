// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Configured assignment and declaration processors.

use super::support::{class, class_id, expr, java, kinds, kt};
use vlie_declaration_types::ItemLoc;
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{Expr, FunctionLoc, Stmt};
use vlie_inference_expressions as expressions;
use vlie_salsa::TestDb;
use vlie_test_mocks::inference::{PretypedWalk, body_context};
use vlie_type_model::{InferTy, PrimitiveType};

#[test]
fn assignment_plugin_does_not_invent_operator_on_unknown_receiver() {
    kt("fun f() { var x = 1; x = 2 }", |mut ctx| {
        let id = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
        let Expr::Assign { target, value } = ctx.bwsm.body.exprs[id] else {
            panic!("assignment")
        };
        expressions::assignment_plugin_attribution::infer_call::<PretypedWalk>(
            &mut ctx, id, target, value,
        );
        assert!(!ctx.compound_assign_operators.contains_key(&id));
        assert!(ctx.in_progress.diagnostics.is_empty());
    });
}

#[test]
fn processor_facts_unconfigured_annotations_do_not_change_inference() {
    java("class C { void f() { int x = 1; } }", |ctx| {
        let written = ctx
            .bwsm
            .body
            .stmts
            .iter()
            .find_map(|(_, stmt)| match stmt {
                Stmt::Let { type_ref, .. } => type_ref.as_ref(),
                _ => None,
            })
            .expect("local type");
        assert!(expressions::processor_facts::inferred_local(&ctx, written, None).is_none());
        assert!(expressions::processor_facts::sneaky_throws(&ctx).is_none());
    });
}

#[test]
fn assignment_plugin_accepts_plain_assign_method_but_requires_unit_result() {
    kt(
        "fun f(x: C, y: C) { x = y }; class C { fun assign(c: C): C = c }",
        |mut ctx| {
            let id = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
            let Expr::Assign { target, value } = ctx.bwsm.body.exprs[id] else {
                panic!("assignment")
            };
            let ty = class(&ctx, "", "C");
            ctx.in_progress.record_expr(target, InferTy::Resolved(ty));
            ctx.in_progress.record_expr(value, InferTy::Resolved(ty));
            expressions::assignment_plugin_attribution::infer_call::<PretypedWalk>(
                &mut ctx, id, target, value,
            );
            assert_eq!(
                ctx.compound_assign_operators.get(&id),
                Some(&vlie_hir_queries::CompoundAssignOperator::Assign)
            );
            assert_eq!(
                kinds(&ctx),
                vec![DiagnosticKind::KAssignmentOperatorReturnsUnit]
            );
            assert_eq!(
                ctx.operator_resolutions.get(&id).map(|(owner, _)| *owner),
                Some(class_id(&ctx, "", "C"))
            );
        },
    );
}

#[test]
fn assignment_plugin_inapplicable_single_member_reports_candidate() {
    kt(
        "fun f(x: C, y: D) { x = y }; class C { fun assign(c: C): C = c }; class D",
        |mut ctx| {
            let id = expr(&ctx, |e| matches!(e, Expr::Assign { .. }));
            let Expr::Assign { target, value } = ctx.bwsm.body.exprs[id] else {
                panic!("assignment")
            };
            let receiver = class(&ctx, "", "C");
            let argument = class(&ctx, "", "D");
            ctx.in_progress
                .record_expr(target, InferTy::Resolved(receiver));
            ctx.in_progress
                .record_expr(value, InferTy::Resolved(argument));
            expressions::assignment_plugin_attribution::infer_call::<PretypedWalk>(
                &mut ctx, id, target, value,
            );
            assert!(!ctx.compound_assign_operators.contains_key(&id));
            assert_eq!(kinds(&ctx), vec![DiagnosticKind::KInapplicableCandidate]);
        },
    );
}

#[test]
fn processor_local_types_use_resolved_identity_and_plugin_activation() {
    use std::sync::Arc;
    use vlie_extension_abi::{ExtensionInfo, LocalKind};
    use vlie_test_mocks::MockExtensionHost;
    let mut fixture = TestDb::new();
    fixture.add_file_at(
        "/w/p/Infer.java",
        "package p; public class Infer {}",
        vlie_salsa::Language::Java,
    );
    fixture.add_file_at(
        "/w/q/Infer.java",
        "package q; public class Infer {}",
        vlie_salsa::Language::Java,
    );
    let (_, file) =
        fixture.add_java("class C { void f() { p.Infer first = null; q.Infer second = null; } }");
    fixture.db_mut().set_extension_host(
        Arc::new(MockExtensionHost::new(vec![ExtensionInfo {
            id: "local".into(),
            content_hash: [1; 32],
            referenced_names: vec!["p.Infer".into()],
            processor: None,
            annotations: vec![],
            local_types: vec![("p.Infer".into(), LocalKind::Final)],
            helpers: vec![],
            stripped_elements: vec![],
            sneaky_throws_annotations: vec![],
            config_files: vec![],
            config_import: None,
        }])),
        Default::default(),
        Default::default(),
    );
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    let ctx = body_context(db, func);
    let locals: Vec<_> = ctx
        .bwsm
        .body
        .stmts
        .iter()
        .filter_map(|(_, stmt)| match stmt {
            Stmt::Let { type_ref, .. } => type_ref.as_ref(),
            _ => None,
        })
        .collect();
    assert_eq!(locals.len(), 2);
    assert_eq!(
        expressions::processor_facts::inferred_local(&ctx, locals[0], None),
        Some(LocalKind::Final)
    );
    assert_eq!(
        expressions::processor_facts::inferred_local(&ctx, locals[1], None),
        None
    );
}

#[test]
fn processor_sneaky_throws_respects_method_slot_and_resolved_class() {
    use std::sync::Arc;
    use vlie_extension_abi::{ExtensionInfo, Fact, Nullness, PluginOutput};
    use vlie_test_mocks::MockExtensionHost;
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java("@p.Gen class C { void f() {} void g() {} } class Ex {}");
    let host = MockExtensionHost::new(vec![ExtensionInfo {
        id: "throws".into(),
        content_hash: [1; 32],
        referenced_names: vec!["p.Gen".into()],
        processor: None,
        annotations: vec!["p.Gen".into()],
        local_types: vec![],
        helpers: vec![],
        stripped_elements: vec![],
        sneaky_throws_annotations: vec![],
        config_files: vec![],
        config_import: None,
    }]);
    host.script(
        "throws",
        "C",
        Ok(PluginOutput {
            members: vec![],
            facts: vec![Fact::SneakyThrows {
                slot: 0,
                types: vec![vlie_extension_abi::Type::Class {
                    name: "Ex".into(),
                    args: vec![],
                    nullable: Nullness::Unknown,
                }],
            }],
        }),
    );
    fixture
        .db_mut()
        .set_extension_host(Arc::new(host), Default::default(), Default::default());
    fixture.seal_workspace();
    let db = fixture.db();
    let f = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    let g = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 1);
    let ctx = body_context(db, f);
    let ex = class_id(&ctx, "", "Ex");
    assert_eq!(
        expressions::processor_facts::sneaky_throws(&ctx),
        Some(vec![ex])
    );
    assert_eq!(
        expressions::processor_facts::sneaky_throws(&body_context(db, g)),
        None
    );
}

#[test]
fn processor_extension_method_matches_pass_and_static_visibility() {
    use expressions::processor_facts::ExtensionPass;
    use std::sync::Arc;
    use vlie_extension_abi::{ExtensionInfo, Fact, Nullness, PluginOutput};
    use vlie_test_mocks::MockExtensionHost;
    let mut fixture = TestDb::new();
    let (_, file) = fixture.add_java("@p.Gen class C { int f(C c) { return c.size(); } } class Ext { public static int size(C c) { return 1; } private static int hidden(C c) { return 2; } }");
    let host = MockExtensionHost::new(vec![ExtensionInfo {
        id: "extensions".into(),
        content_hash: [1; 32],
        referenced_names: vec!["p.Gen".into(), "Ext".into()],
        processor: None,
        annotations: vec!["p.Gen".into()],
        local_types: vec![],
        helpers: vec![],
        stripped_elements: vec![],
        sneaky_throws_annotations: vec![],
        config_files: vec![],
        config_import: None,
    }]);
    host.script(
        "extensions",
        "C",
        Ok(PluginOutput {
            members: vec![],
            facts: vec![Fact::ExtensionMethods {
                suppress_base_methods: true,
                types: vec![vlie_extension_abi::Type::Class {
                    name: "Ext".into(),
                    args: vec![],
                    nullable: Nullness::Unknown,
                }],
            }],
        }),
    );
    fixture
        .db_mut()
        .set_extension_host(Arc::new(host), Default::default(), Default::default());
    fixture.seal_workspace();
    let db = fixture.db();
    let func = FunctionLoc::of_member(db, file, ItemLoc::top_level(0), 0);
    let mut ctx = body_context(db, func);
    let id = expr(
        &ctx,
        |e| matches!(e, Expr::Call { method_name, .. } if method_name == "size"),
    );
    let Expr::Call {
        receiver: Some(receiver),
        ..
    } = ctx.bwsm.body.exprs[id]
    else {
        panic!("receiver")
    };
    let ty = class(&ctx, "", "C");
    ctx.in_progress.record_expr(receiver, InferTy::Resolved(ty));
    assert!(
        expressions::processor_facts::extension_call::<PretypedWalk>(
            &mut ctx,
            id,
            receiver,
            "size",
            &[],
            &[],
            ExtensionPass::AfterBase
        )
        .is_none()
    );
    assert!(
        expressions::processor_facts::extension_call::<PretypedWalk>(
            &mut ctx,
            id,
            receiver,
            "hidden",
            &[],
            &[],
            ExtensionPass::BeforeBase
        )
        .is_none()
    );
    let result = expressions::processor_facts::extension_call::<PretypedWalk>(
        &mut ctx,
        id,
        receiver,
        "size",
        &[],
        &[],
        ExtensionPass::BeforeBase,
    );
    assert_eq!(
        result,
        Some(InferTy::Resolved(ctx.value_type(PrimitiveType::Int)))
    );
    assert!(ctx.in_progress.diagnostics.is_empty());
}
