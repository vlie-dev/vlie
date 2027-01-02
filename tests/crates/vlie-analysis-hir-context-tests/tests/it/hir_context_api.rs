// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a context computes lazily: the flow graph of the provider it is
//! built with, and the implicit receivers of the body it is given.

use std::cell::Cell;
use std::sync::Arc;

use vlie_analysis_hir_context::{
    HirCheck, HirContext, HirFileContext, HirVisitor, run_checks_on_body,
};
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{Expr, FunctionLoc, InferenceResult, file_functions, function_body};
use vlie_inference_bodies::inference;
use vlie_salsa::TestDb;
use vlie_type_model::Type;

use crate::support::enable;

#[test]
fn context_exposes_body_scopes_and_lazy_cfg() {
    struct InspectCheck;
    thread_local! {
        static SAW_SCOPES_AND_CFG: Cell<bool> = const { Cell::new(false) };
        static GRAPH_BUILDS: Cell<usize> = const { Cell::new(0) };
    }
    fn counted_cached_graph<'db>(cx: &HirContext<'_, 'db>) -> Arc<vlie_cfg_queries::Cfg<'db>> {
        GRAPH_BUILDS.with(|builds| builds.set(builds.get() + 1));
        HirContext::cached_graph(cx)
    }
    struct InspectVisitor;
    impl HirVisitor for InspectVisitor {
        fn finish(&mut self, cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
            let scopes = cx.scopes();
            let cfg = cx.cfg();
            let reachable = vlie_cfg_queries::reachable_blocks(cfg);
            let ok = !scopes.expr_scopes.is_empty() && reachable.contains(&cfg.exit);
            SAW_SCOPES_AND_CFG.with(|seen| seen.set(ok));
        }
    }
    impl HirCheck for InspectCheck {
        fn name(&self) -> &'static str {
            "inspect-scopes-cfg"
        }
        fn codes(&self) -> &'static [DiagnosticKind] {
            &[DiagnosticKind::DivisionByConstantZero]
        }
        fn visitor(&self) -> Box<dyn HirVisitor> {
            Box::new(InspectVisitor)
        }
    }

    let (mut db, sf) = TestDb::single_java("class T { int f() { int x = 1; return x; } }");
    db.seal_workspace();
    let func = file_functions(db.db(), sf)[0];
    let bwsm = function_body(db.db(), func);
    let infer = inference(db.db(), func);
    let shared = HirFileContext::new(db.db(), sf);
    let cx = HirContext::new(db.db(), func, &shared, &bwsm, &infer, counted_cached_graph);
    assert_eq!(GRAPH_BUILDS.with(Cell::get), 0);
    SAW_SCOPES_AND_CFG.with(|seen| seen.set(false));
    let mut out = Vec::new();
    run_checks_on_body(&cx, &[&InspectCheck], &mut out);
    assert!(SAW_SCOPES_AND_CFG.with(Cell::get));
    let cached = vlie_cfg_queries::body_flow_graph(db.db(), func).unwrap();
    assert!(std::ptr::eq(cx.cfg(), cached.as_ref()));
    assert_eq!(GRAPH_BUILDS.with(Cell::get), 1);
}

#[test]
fn context_respects_explicit_graph_provider_and_caches_once() {
    thread_local! {
        static BUILDS: Cell<usize> = const { Cell::new(0) };
    }
    fn supplied_graph<'db>(cx: &HirContext<'_, 'db>) -> Arc<vlie_cfg_queries::Cfg<'db>> {
        BUILDS.with(|builds| builds.set(builds.get() + 1));
        HirContext::input_graph(cx)
    }

    let (mut db, sf) = TestDb::single_java("class T { int f() { return 1; } }");
    db.seal_workspace();
    let func = file_functions(db.db(), sf)[0];
    let original = function_body(db.db(), func);
    let mut bwsm = original.as_ref().clone();
    let original_root = bwsm.body.body_expr.take().unwrap();
    let infer = inference(db.db(), func);
    BUILDS.with(|builds| builds.set(0));
    let shared = HirFileContext::new(db.db(), sf);
    let cx = HirContext::new(db.db(), func, &shared, &bwsm, &infer, supplied_graph);
    assert_eq!(BUILDS.with(Cell::get), 0);
    let graph = cx.cfg();
    let cached = vlie_cfg_queries::body_flow_graph(db.db(), func).unwrap();
    assert!(cached.expr_block_map.contains_key(&original_root));
    assert!(!graph.expr_block_map.contains_key(&original_root));
    assert!(std::ptr::eq(cx.cfg(), graph));
    assert_eq!(BUILDS.with(Cell::get), 1);
}

#[test]
fn cached_graph_uses_its_input_on_a_missing_file() {
    let mut db = TestDb::new();
    let (source, _) = db.add_file_at("body.kts", "1 + 2", Language::KotlinScript);
    db.seal_workspace();
    let (detached, detached_id) = db.add_file_at("detached.kts", "1 + 2", Language::KotlinScript);
    db.db_mut().remove_file(&detached_id);
    let db = db.db();
    let original = FunctionLoc::script(db, source.file_id(db));
    let body = function_body(db, original);
    let inferred = inference(db, original);
    let func = FunctionLoc::script(db, detached_id);
    assert!(vlie_cfg_queries::body_flow_graph(db, func).is_none());

    let shared = HirFileContext::new(db, detached);
    let cx = HirContext::new(
        db,
        func,
        &shared,
        &body,
        &inferred,
        HirContext::cached_graph,
    );
    let literals: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter_map(|(id, expr)| matches!(expr, Expr::Literal(_)).then_some(id))
        .collect();
    assert_eq!(literals.len(), 2);
    assert!(
        literals
            .iter()
            .all(|id| cx.cfg().expr_block_map.contains_key(id))
    );
}

#[test]
fn context_check_enabled_follows_file_configuration() {
    let (mut db, sf) = TestDb::single_java("class T { int f() { return 1; } }");
    db.seal_workspace();
    {
        let func = file_functions(db.db(), sf)[0];
        let bwsm = function_body(db.db(), func);
        let infer = inference(db.db(), func);
        let shared = HirFileContext::new(db.db(), sf);
        let cx = HirContext::new(
            db.db(),
            func,
            &shared,
            &bwsm,
            &infer,
            HirContext::cached_graph,
        );
        assert!(!cx.check_enabled(DiagnosticKind::DivisionByConstantZero));
    }

    enable(&mut db, &[DiagnosticKind::DivisionByConstantZero]);
    let func = file_functions(db.db(), sf)[0];
    let bwsm = function_body(db.db(), func);
    let infer = inference(db.db(), func);
    let shared = HirFileContext::new(db.db(), sf);
    let cx = HirContext::new(
        db.db(),
        func,
        &shared,
        &bwsm,
        &infer,
        HirContext::cached_graph,
    );
    assert!(cx.check_enabled(DiagnosticKind::DivisionByConstantZero));
}

/// The receivers at an expression follow the scope the supplied body gives
/// it, and the whole body's scope where it gives none.
#[test]
fn implicit_receivers_follow_the_supplied_body_scopes() {
    let (mut db, file) = TestDb::single_kotlin("fun f() { run { value } }");
    db.seal_workspace();
    let db = db.db();
    let func = file_functions(db, file)[0];
    let original = function_body(db, func);
    let mut body = original.as_ref().clone();
    let (expr, scope) = body
        .scopes
        .expr_scopes
        .iter()
        .find_map(|(&expr, &scope)| {
            body.scopes
                .lambda_scopes(scope)
                .next()
                .map(|lambda| (expr, lambda))
        })
        .expect("expression inside a lambda");
    let ty = Type::new_unit(db);
    let entry = vlie_hir_queries::LambdaReceiverEntry { ty, label: None };
    let extras = vlie_hir_queries::InferenceExtras {
        lambda_receivers: vlie_hir_queries::SparseMap::from_entries(vec![(scope, entry)]),
        ..Default::default()
    };
    let inferred = InferenceResult::new(
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        Default::default(),
        Vec::new(),
        extras,
    );
    let shared = HirFileContext::new(db, file);
    let receivers = |body| {
        HirContext::new(db, func, &shared, body, &inferred, HirContext::input_graph)
            .implicit_receivers(expr)
    };
    assert!(receivers(original.as_ref()) == [ty]);
    body.scopes.expr_scopes.insert(expr, body.scopes.root);
    assert!(receivers(&body).is_empty());
    let mut unplaced = original.as_ref().clone();
    unplaced.scopes.expr_scopes.remove(&expr);
    assert!(receivers(&unplaced).is_empty());
}
