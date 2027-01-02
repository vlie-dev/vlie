// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;

use vlie_salsa::TestDb;

use std::sync::Arc;
use vlie_analysis_hir_context::{
    HirCheck, HirContext, HirFileContext, HirVisitor, run_checks_on_body,
};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_hir_queries::{HirNode, InferenceResult, file_functions, function_body};
use vlie_inference_bodies::inference;
use vlie_type_model::Type;

/// Record the public visitor callbacks with body-local identities.
#[derive(Debug, PartialEq, Eq)]
enum Event {
    EnterExpr(u32),
    ExitExpr(u32),
    EnterStmt(u32),
    ExitStmt(u32),
    Finish,
}

thread_local! {
    static EVENTS: std::cell::RefCell<Vec<Event>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct TracingCheck;
struct TracingVisitor;
impl HirVisitor for TracingVisitor {
    fn enter<'db>(&mut self, node: HirNode<'db>, _: &HirContext<'_, 'db>, _: &mut Vec<Diagnostic>) {
        let event = match node {
            HirNode::Expr(id) => Event::EnterExpr(id.into_raw().into_u32()),
            HirNode::Stmt(id) => Event::EnterStmt(id.into_raw().into_u32()),
        };
        EVENTS.with(|events| events.borrow_mut().push(event));
    }

    fn exit<'db>(&mut self, node: HirNode<'db>, _: &HirContext<'_, 'db>, _: &mut Vec<Diagnostic>) {
        let event = match node {
            HirNode::Expr(id) => Event::ExitExpr(id.into_raw().into_u32()),
            HirNode::Stmt(id) => Event::ExitStmt(id.into_raw().into_u32()),
        };
        EVENTS.with(|events| events.borrow_mut().push(event));
    }

    fn finish(&mut self, _: &HirContext<'_, '_>, _: &mut Vec<Diagnostic>) {
        EVENTS.with(|events| events.borrow_mut().push(Event::Finish));
    }
}
impl HirCheck for TracingCheck {
    fn name(&self) -> &'static str {
        "tracing"
    }
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::DivisionByConstantZero]
    }
    fn visitor(&self) -> Box<dyn HirVisitor> {
        Box::new(TracingVisitor)
    }
}

#[test]
fn walk_visits_every_node_of_a_body() {
    use Event::*;
    use vlie_hir_queries::{BodyOwner, Expr, Stmt};

    let (mut db, sf) = TestDb::single_java("class T { int f() { int x = 1 + 2; return x; } }");
    db.seal_workspace();
    let func = file_functions(db.db(), sf)
        .into_iter()
        .find(|f| f.owner(db.db()) == BodyOwner::Member(0))
        .expect("the declared method");
    let bwsm = function_body(db.db(), func);
    let body = &bwsm.body;
    let root = body.body_expr.expect("method block");
    let Expr::Block {
        stmts, tail: None, ..
    } = &body.exprs[root]
    else {
        panic!("expected a block")
    };
    let [decl, ret_stmt] = stmts.as_ref() else {
        panic!("expected declaration and return statement")
    };
    let Stmt::Let {
        initializer: Some(sum),
        ..
    } = body.stmts[*decl]
    else {
        panic!("expected initialized local")
    };
    let Expr::BinaryOp { lhs, rhs, .. } = body.exprs[sum] else {
        panic!("expected binary initializer")
    };
    let Stmt::Expr(ret) = body.stmts[*ret_stmt] else {
        panic!("expected expression statement")
    };
    let Expr::Return {
        value: Some(value), ..
    } = body.exprs[ret]
    else {
        panic!("expected return value")
    };
    let raw = |id: vlie_hir_queries::ExprId<'_>| id.into_raw().into_u32();
    let root = raw(root);
    let sum = raw(sum);
    let lhs = raw(lhs);
    let rhs = raw(rhs);
    let ret = raw(ret);
    let value = raw(value);
    let decl = decl.into_raw().into_u32();
    let ret_stmt = ret_stmt.into_raw().into_u32();

    EVENTS.with(|events| events.borrow_mut().clear());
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
    run_checks_on_body(&cx, &[&TracingCheck], &mut Vec::new());
    let actual = EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()));
    assert_eq!(
        actual,
        [
            EnterExpr(root),
            EnterStmt(decl),
            EnterExpr(sum),
            EnterExpr(lhs),
            ExitExpr(lhs),
            EnterExpr(rhs),
            ExitExpr(rhs),
            ExitExpr(sum),
            ExitStmt(decl),
            EnterStmt(ret_stmt),
            EnterExpr(ret),
            EnterExpr(value),
            ExitExpr(value),
            ExitExpr(ret),
            ExitStmt(ret_stmt),
            ExitExpr(root),
            Finish,
        ]
    );
}

/// Turn on `kind`, which is off by default.
fn enable(db: &mut TestDb, kind: DiagnosticKind) {
    enable_all(db, &[kind]);
}

/// Turn on each diagnostic in `kinds`, which are off by default.
fn enable_all(db: &mut TestDb, kinds: &[DiagnosticKind]) {
    let config = vlie_salsa::DiagnosticsConfig::new(
        db.db(),
        Default::default(),
        Default::default(),
        kinds
            .iter()
            .map(|kind| (kind.code().to_string(), kind.default_severity()))
            .collect(),
        Default::default(),
        true,
        None,
        None,
    );
    db.db_mut().set_diagnostics_config(config);
}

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

    enable(&mut db, DiagnosticKind::DivisionByConstantZero);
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

/// A check that asks for the implicit receivers at a use reads the
/// inference result its pass holds: K15001 at each bare use of a member,
/// Supply the same expressions with a different lexical scope mapping.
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
}
