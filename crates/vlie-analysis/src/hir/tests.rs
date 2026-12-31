// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;

use vlie_common::depth;
use vlie_salsa::TestDb;

use super::*;

/// A toy check that counts how many nodes the walk enters, proving the
/// framework wires a visitor through the non-recursive walk end to end.
struct CountingCheck;

thread_local! {
    static ENTERED: Cell<usize> = const { Cell::new(0) };
}

struct CountingVisitor;
impl HirVisitor for CountingVisitor {
    fn enter<'db>(
        &mut self,
        _node: HirNode<'db>,
        _cx: &HirContext<'_, 'db>,
        _out: &mut Vec<Diagnostic>,
    ) {
        ENTERED.with(|c| c.set(c.get() + 1));
    }
}
impl HirCheck for CountingCheck {
    fn name(&self) -> &'static str {
        "counting"
    }
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::DivisionByConstantZero]
    }
    fn visitor(&self) -> Box<dyn HirVisitor> {
        Box::new(CountingVisitor)
    }
}

#[test]
fn walk_visits_every_node_of_a_body() {
    let (mut db, sf) = TestDb::single_java("class T { int f() { int x = 1 + 2; return x; } }");
    db.seal_workspace();
    let checks: [&dyn HirCheck; 1] = [&CountingCheck];
    ENTERED.with(|c| c.set(0));
    let mut total = 0usize;
    for func in file_functions(db.db(), sf) {
        let bwsm = function_body(db.db(), func);
        let infer = inference(db.db(), func);
        let shared = crate::hir::HirFileContext::new(db.db(), sf);
        let cx = HirContext::new(
            db.db(),
            func,
            &shared,
            &bwsm,
            &infer,
            HirContext::cached_graph,
        );
        let mut out = Vec::new();
        run_checks_on_body(&cx, &checks, &mut out);
        total += ENTERED.with(|c| c.get());
        ENTERED.with(|c| c.set(0));
    }
    // Block, Let, `1+2`, `1`, `2`, Return, `x` — the body has several nodes;
    // the exact count is not the point, only that the walk drove the visitor.
    assert!(
        total >= 5,
        "walk should have entered several nodes, got {total}"
    );
}

/// The stack the Rust runtime gives a spawned thread by default. The test
/// sets it outright, so `RUST_MIN_STACK` can't widen it.
const DEFAULT_THREAD_STACK: usize = 2 * 1024 * 1024;

#[test]
fn deep_analysis_of_nested_java_on_the_default_stack() {
    // Each unbraced loop wraps its body in three HIR expressions.
    let nesting = depth::MAX_DEPTH as usize * 3 / 4;
    let prefix = format!(
        "public class C {{ public C(boolean c) {{ int unset; {}",
        "while (c) ".repeat(nesting),
    );
    let source = format!(
        "{prefix}{{ var v; Nope n = null; int d = 1 / 0; unset++; open(); }} }} public void open() {{}} }}"
    );
    check_deep_analysis(
        Language::Java,
        &source,
        prefix.len(),
        [
            (DiagnosticKind::JVarWithoutInitializer, "v"),
            (DiagnosticKind::UnresolvedTypeRef, "Nope"),
            (DiagnosticKind::DivisionByConstantZero, "0"),
            (DiagnosticKind::VariableMightNotBeInitialized, "unset"),
        ],
        &[(DiagnosticKind::PossibleThisEscape, "(")],
    );
}

#[test]
fn deep_analysis_of_nested_kotlin_on_the_default_stack() {
    let nesting = depth::MAX_DEPTH as usize * 3 / 4;
    let prefix = format!(
        "fun f(c: Boolean) {{ val unset: Int; {}",
        "while (c) {".repeat(nesting),
    );
    let source = format!(
        "{prefix}this; val d = 1 / 0; unset + 1; break@nope{} }}",
        "}".repeat(nesting),
    );
    check_deep_analysis(
        Language::Kotlin,
        &source,
        prefix.len(),
        [
            (DiagnosticKind::KUndefinedLabel, "break@nope"),
            (DiagnosticKind::KNoThis, "this"),
            (DiagnosticKind::KDivisionByZero, "1 / 0"),
            (DiagnosticKind::KUninitializedVariable, "unset"),
        ],
        &[],
    );
}

/// Run every query — parsing, lowering, and the syntax, semantic, HIR and
/// flow drivers — over `source` on a default-size stack. Each pass must
/// report its `expected` kind once, at the given text past `innermost`, the
/// offset where the deepest block starts. The syntax kind comes from a
/// check that walks the tree, since a lexer finding would survive a walk
/// that stops short.
fn check_deep_analysis(
    language: Language,
    source: &str,
    innermost: usize,
    expected: [(DiagnosticKind, &str); 4],
    extra_hir: &[(DiagnosticKind, &str)],
) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(DEFAULT_THREAD_STACK)
            .spawn_scoped(scope, move || {
                let (mut db, file) = match language {
                    Language::Java => TestDb::single_java(source),
                    _ => TestDb::single_kotlin(source),
                };
                db.seal_workspace();
                enable_all(
                    &mut db,
                    &[
                        DiagnosticKind::DivisionByConstantZero,
                        DiagnosticKind::PossibleThisEscape,
                    ],
                );
                assert_lowered_past_the_depth_limit(db.db(), file, innermost);
                let db = db.db();
                let passes = [
                    vlie_parser::queries::syntax_diagnostics(db, file),
                    crate::semantic::semantic_diagnostics(db, file),
                    hir_diagnostics(db, file),
                    vlie_cfg::file_flow_diagnostics(db, file),
                ];
                for (reported, (kind, text)) in passes.iter().zip(expected) {
                    let found: Vec<_> = reported
                        .iter()
                        .filter(|d| d.kind == kind)
                        .map(|d| {
                            assert!(usize::from(d.range.start()) >= innermost);
                            source[d.range].trim()
                        })
                        .collect();
                    assert_eq!(found, [text], "{kind:?} in {reported:?}");
                }
                for &(kind, text) in extra_hir {
                    let found: Vec<_> = passes[2]
                        .iter()
                        .filter(|d| d.kind == kind)
                        .map(|d| {
                            assert!(usize::from(d.range.start()) >= innermost);
                            source[d.range].trim()
                        })
                        .collect();
                    assert_eq!(found, [text], "{kind:?} in {:?}", passes[2]);
                }
            })
            .expect("spawn the default-stack thread")
            .join()
            .expect("the deep analysis completed");
    });
}

/// Lower every body of `file` and require that the code past `innermost`
/// sits deeper in the HIR than [`depth::MAX_DEPTH`], with no subtree
/// dropped for the depth limit.
fn assert_lowered_past_the_depth_limit(db: &dyn Db, file: SourceFile, innermost: usize) {
    let mut deepest = 0;
    for func in file_functions(db, file) {
        let body = function_body(db, func);
        assert!(body.source_map.diagnostics().is_empty());
        let mut level = 0;
        walk_body(&body.body, |step| match step {
            WalkStep::Enter(node) => {
                level += u32::from(node.as_expr().is_some());
                if let Some(expr) = node.as_expr()
                    && usize::from(
                        body.source_map
                            .expr_range_at(expr, vlie_hir::body_base_offset(db, func))
                            .start(),
                    ) >= innermost
                {
                    deepest = deepest.max(level);
                }
            }
            WalkStep::Exit(node) => level -= u32::from(node.as_expr().is_some()),
        });
    }
    assert!(deepest > depth::MAX_DEPTH, "innermost code is at {deepest}");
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

/// Every built-in HIR check reports a code, so configuration can turn
/// it off (REQ-3915).
#[test]
fn every_hir_check_reports_a_code() {
    for language in [Language::Java, Language::Kotlin] {
        for check in builtin_hir_file_checks(language) {
            assert!(
                !check.codes().is_empty(),
                "{} reports no code",
                check.name()
            );
        }
        for check in builtin_hir_checks(language) {
            assert!(
                !check.codes().is_empty(),
                "{} reports no code",
                check.name()
            );
        }
    }
}

#[test]
fn context_exposes_body_scopes_and_lazy_cfg() {
    struct InspectCheck;
    thread_local! {
        static SAW_SCOPES_AND_CFG: Cell<bool> = const { Cell::new(false) };
    }
    struct InspectVisitor;
    impl HirVisitor for InspectVisitor {
        fn finish(&mut self, cx: &HirContext<'_, '_>, _out: &mut Vec<Diagnostic>) {
            let scopes = cx.scopes();
            let cfg = cx.cfg();
            let reachable = vlie_cfg::reachable_blocks(cfg);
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
    let shared = crate::hir::HirFileContext::new(db.db(), sf);
    let cx = HirContext::new(
        db.db(),
        func,
        &shared,
        &bwsm,
        &infer,
        HirContext::cached_graph,
    );
    assert!(cx.cfg.get().is_none());
    SAW_SCOPES_AND_CFG.with(|seen| seen.set(false));
    let mut out = Vec::new();
    run_checks_on_body(&cx, &[&InspectCheck], &mut out);
    assert!(SAW_SCOPES_AND_CFG.with(Cell::get));
    let cached = vlie_cfg::body_flow_graph(db.db(), func).unwrap();
    assert!(std::ptr::eq(cx.cfg(), cached.as_ref()));
}

#[test]
fn context_respects_explicit_graph_provider_and_caches_once() {
    thread_local! {
        static BUILDS: Cell<usize> = const { Cell::new(0) };
    }
    fn supplied_graph<'db>(cx: &HirContext<'_, 'db>) -> Arc<vlie_cfg::Cfg<'db>> {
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
    let shared = crate::hir::HirFileContext::new(db.db(), sf);
    let cx = HirContext::new(db.db(), func, &shared, &bwsm, &infer, supplied_graph);
    assert_eq!(BUILDS.with(Cell::get), 0);
    let graph = cx.cfg();
    let cached = vlie_cfg::body_flow_graph(db.db(), func).unwrap();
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
        let shared = crate::hir::HirFileContext::new(db.db(), sf);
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
    let shared = crate::hir::HirFileContext::new(db.db(), sf);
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
/// and K07004 at a name only an outer instance has.
#[test]
fn a_check_of_implicit_receivers_infers_no_body_again() {
    let member = "class C(val size: Int) { fun f(): Int { return size } }";
    let outer = "class Outer(val size: Int) { class In { fun f(): Int { return size } } }";
    for (source, reported) in [
        (member, None),
        (outer, Some(DiagnosticKind::KInaccessibleOuterClassReceiver)),
    ] {
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let (file, _) = db.add_file_at("C.kt", source, Language::Kotlin);
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        let found = hir_diagnostics(db.db(), file);
        assert!(found.iter().map(|d| d.kind).eq(reported), "{found:?}");
        let entries = logs.lock().take().expect("the log is on");
        let runs = |query: &str| {
            let is_run = |line: &&String| line.contains("WillExecute") && line.contains(query);
            entries.iter().filter(is_run).count()
        };
        assert!(runs("inference_acyclic(") > 0, "{source}");
        assert_eq!(runs("inference_cyclic("), 0, "{source}");
    }
}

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
    let entry = vlie_hir::LambdaReceiverEntry { ty, label: None };
    let extras = vlie_hir::InferenceExtras {
        lambda_receivers: vlie_hir::SparseMap::from_entries(vec![(scope, entry)]),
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
