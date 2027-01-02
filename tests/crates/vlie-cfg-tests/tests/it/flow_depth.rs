// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stack-safety regressions for Java capture and nested assignment analysis.

use rowan::{TextRange, TextSize};
use vlie_cfg_queries::{
    Cfg, FlowBody, cfg, declared_in_all, definite_assignment_with_lambdas, not_effectively_final,
};
use vlie_diagnostics::DiagnosticKind;
use vlie_gold::hir::{collect_java_functions, collect_kotlin_functions};
use vlie_hir_queries::{BodyWithSourceMap, Expr, WalkStep, function_body, walk_body};
use vlie_runtime::depth;
use vlie_salsa::TestDb;

#[test]
fn deeply_nested_java_capture_is_reported_on_the_default_stack() {
    // Each unbraced for-loop wraps its nested statement in three HIR
    // expressions. The initializer block holds the loop and its body block.
    let nesting = depth::MAX_DEPTH as usize * 3 / 4;
    let prefix = format!(
        "class C {{ interface Action {{ void run(); }} void consume(int value) {{}}\
         void f() {{ int changed = 0; changed++; Action action = () -> {{ {}consume(",
        "for (;;) ".repeat(nesting),
    );
    let range = TextRange::at(TextSize::of(prefix.as_str()), TextSize::of("changed"));
    let source = format!("{prefix}changed);}};}}}}");

    // Build the upstream models on the analysis worker stack and run only
    // the capture pass on the default stack.
    std::thread::Builder::new()
        .stack_size(depth::stack_size())
        .spawn(move || {
            let (db, file) = TestDb::single_java(&source);
            let function = java_function(&db, file);
            let body = function_body(db.db(), function);
            let mut level = 0;
            let mut reached = false;
            walk_body(&body.body, |step| match step {
                WalkStep::Enter(node) => {
                    level += u32::from(node.as_expr().is_some());
                    if let Some(expr) = node.as_expr()
                        && body.source_map.expr_range_at(
                            expr,
                            vlie_hir_queries::body_base_offset(db.db(), function),
                        ) == range
                    {
                        assert!(level > depth::MAX_DEPTH);
                        reached = true;
                    }
                }
                WalkStep::Exit(node) => level -= u32::from(node.as_expr().is_some()),
            });
            assert!(reached, "the capture must survive lowering");
            let flow = FlowBody::prepare(db.db(), function).expect("f has a body");
            let graph = flow.graph();
            std::thread::scope(|scope| {
                let graph = &graph;
                scope
                    .spawn(move || {
                        let diagnostics = flow.java_capture_diagnostics(graph);
                        let captures: Vec<_> = diagnostics
                            .iter()
                            .filter(|d| d.kind == DiagnosticKind::NonEffectivelyFinalCapture)
                            .map(|d| d.range)
                            .collect();
                        assert_eq!(captures, [range]);
                    })
                    .join()
                    .expect("capture analysis thread completed");
            });
        })
        .expect("spawn capture preparation thread")
        .join()
        .expect("capture preparation thread completed");
}

#[test]
fn deeply_nested_java_lambdas_keep_assignment_state() {
    // Expression-bodied lambdas nest one expression per level. Leave room
    // for the enclosing and innermost blocks and the final read and write.
    let nesting = depth::MAX_DEPTH as usize - 16;
    let source = format!(
        "class C {{ interface Action {{ Action run(); }} void f(int assigned) {{\
         int missing; int before = missing;\
         Action lambda = {}() -> {{ int value = missing + assigned; assigned = 1;\
         return null; }}; int after = missing; }} }}",
        "() -> ".repeat(nesting - 1),
    );
    check_nested_assignment(&source, TestDb::single_java, java_function, nesting);
}

#[test]
fn deeply_nested_kotlin_lambdas_keep_assignment_state() {
    let nesting = depth::MAX_DEPTH as usize - 16;
    let source = format!(
        "fun f(input: Int) {{ var assigned = input; val missing: Int; val before = missing;\
         val lambda = {}fun() {{ val value = missing + assigned; assigned = 1 }};\
         val after = missing }}",
        "fun() = ".repeat(nesting - 1),
    );
    check_nested_assignment(
        &source,
        TestDb::single_kotlin,
        |db, file| collect_kotlin_functions(db, file)[0].1,
        nesting,
    );
}

#[test]
fn nested_assignment_beyond_the_hir_depth_budget() {
    // The iterative CFG builder can lower HIR deeper than the source parser
    // can produce. Exercise that invariant without changing the thread stack.
    let source = "class C { interface Action { Action run(); } void f(int assigned) {\
                  int missing; int before = missing; Action lambda = () -> {\
                  int value = missing + assigned; assigned = 1; return null; };\
                  int after = missing; } }";
    let nesting = depth::MAX_DEPTH as usize * 4;
    std::thread::Builder::new()
        .stack_size(depth::stack_size())
        .spawn(move || {
            let (db, file) = TestDb::single_java(source);
            let function = java_function(&db, file);
            let body = function_body(db.db(), function);
            let mut hir = body.body.clone();
            let (lambda, mut inner) = hir
                .exprs
                .iter()
                .find_map(|(id, expr)| match expr {
                    Expr::Lambda { body, .. } => Some((id, *body)),
                    _ => None,
                })
                .expect("source contains one lambda");
            for _ in 1..nesting {
                inner = hir.exprs.alloc(Expr::Lambda {
                    params: Box::default(),
                    param_types: Box::default(),
                    return_type: None,
                    body: inner,
                    label: None,
                    signature: None,
                });
            }
            let Expr::Lambda {
                body: inner_body, ..
            } = &mut hir.exprs[lambda]
            else {
                unreachable!("selected lambda expression");
            };
            *inner_body = inner;
            let graph = cfg(&hir, &body.scopes, &Default::default(), &Default::default());
            check_nested_graph(
                source,
                &body,
                &graph,
                nesting,
                vlie_hir_queries::body_base_offset(db.db(), function),
            );
        })
        .expect("spawn CFG preparation thread")
        .join()
        .expect("CFG preparation thread completed");
}

fn java_function(db: &TestDb, file: vlie_salsa::SourceFile) -> vlie_hir_queries::FunctionLoc<'_> {
    collect_java_functions(db, file)
        .into_iter()
        .find(|(name, _)| name.ends_with(".f"))
        .expect("generated Java source declares f")
        .1
}

fn check_nested_assignment(
    source: &str,
    setup: impl FnOnce(&str) -> (TestDb, vlie_salsa::SourceFile) + Send,
    function: impl for<'db> FnOnce(
        &'db TestDb,
        vlie_salsa::SourceFile,
    ) -> vlie_hir_queries::FunctionLoc<'db>
    + Send,
    nesting: usize,
) {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(depth::stack_size())
            .spawn_scoped(scope, move || {
                let (db, file) = setup(source);
                let function = function(&db, file);
                let body = function_body(db.db(), function);
                let graph = FlowBody::prepare(db.db(), function)
                    .expect("f has a body")
                    .graph();
                check_nested_graph(
                    source,
                    &body,
                    &graph,
                    nesting,
                    vlie_hir_queries::body_base_offset(db.db(), function),
                );
            })
            .expect("spawn CFG preparation thread")
            .join()
            .expect("CFG preparation thread completed");
    });
}

fn check_nested_graph<'db>(
    source: &str,
    body: &BodyWithSourceMap<'db>,
    graph: &Cfg<'db>,
    nesting: usize,
    body_base: TextSize,
) {
    let mut leaf = graph;
    for _ in 0..nesting {
        assert_eq!(leaf.nested.len(), 1);
        leaf = &leaf.nested[0].graph;
    }
    assert!(leaf.nested.is_empty());
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                let errors = definite_assignment_with_lambdas(graph).errors;
                let reads: Vec<_> = errors
                    .iter()
                    .map(|error| {
                        assert_eq!(body.body.bindings[error.binding].name, "missing");
                        body.source_map.expr_range_at(error.use_expr, body_base)
                    })
                    .collect();
                let expected: Vec<_> = source
                    .match_indices(" missing")
                    .skip(1)
                    .map(|(start, name)| {
                        TextRange::at(TextSize::of(&source[..start]), TextSize::of(name))
                    })
                    .collect();
                assert_eq!(reads, expected);
                let non_final: Vec<_> = not_effectively_final(graph)
                    .into_iter()
                    .map(|binding| body.body.bindings[binding].name.clone())
                    .collect();
                assert_eq!(non_final, ["assigned"]);
                assert!(
                    declared_in_all(graph)[&std::ptr::from_ref(graph)]
                        .iter()
                        .any(|&binding| body.body.bindings[binding].name == "value")
                );
            })
            .join()
            .expect("assignment analysis thread completed");
    });
}
