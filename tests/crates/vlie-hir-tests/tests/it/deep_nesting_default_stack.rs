// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Default-stack (2 MiB) deep-nesting regressions for Java and Kotlin HIR
//! lowering (`REQ-9889`).

use vlie_hir_queries::{
    Body, BodyOwner, Expr, ExprId, Literal, LiteralKind, Pat, Stmt, file_functions, function_body,
};
use vlie_parse_queries::{ParseMode, parse_java, parse_kotlin};
use vlie_runtime::depth;
use vlie_test_mocks::TestDb;

const DEFAULT_THREAD_STACK: usize = 2 * 1024 * 1024;

fn on_default_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(DEFAULT_THREAD_STACK)
        .spawn(f)
        .expect("spawn default-stack thread")
        .join()
        .expect("default-stack thread completed without stack overflow")
}

/// Iteratively compute the maximum reachable expression/statement depth from
/// `root` and whether a leaf matching `is_leaf` is reachable.
fn measure_reachable<'db>(
    body: &Body<'db>,
    root: ExprId<'db>,
    mut is_leaf: impl FnMut(&Body<'db>, ExprId<'db>) -> bool,
) -> (usize, bool) {
    let mut max_depth = 0usize;
    let mut found_leaf = false;
    let mut stack = vec![(root, 0usize)];
    while let Some((id, d)) = stack.pop() {
        if d > max_depth {
            max_depth = d;
        }
        if is_leaf(body, id) {
            found_leaf = true;
        }
        let next = d + 1;
        match &body.exprs[id] {
            Expr::Block { stmts, tail, .. } => {
                if let Some(t) = tail {
                    stack.push((*t, next));
                }
                for &s in stmts.iter() {
                    match &body.stmts[s] {
                        Stmt::Expr(e) => stack.push((*e, next)),
                        Stmt::Let { initializer, .. } => {
                            if let Some(init) = initializer {
                                stack.push((*init, next));
                            }
                        }
                    }
                }
            }
            Expr::UnaryOp { expr, .. }
            | Expr::Return {
                value: Some(expr), ..
            }
            | Expr::Throw(expr)
            | Expr::Spread(expr)
            | Expr::NotNullAssert(expr)
            | Expr::Cast { expr, .. }
            | Expr::TypeCheck { expr, .. }
            | Expr::Annotated { expr, .. }
            | Expr::Yield { value: expr }
            | Expr::ForEach { source: expr, .. } => stack.push((*expr, next)),
            Expr::BinaryOp { lhs, rhs, .. }
            | Expr::Assign {
                target: lhs,
                value: rhs,
            }
            | Expr::CompoundAssign {
                target: lhs,
                value: rhs,
                ..
            }
            | Expr::Index {
                base: lhs,
                index: rhs,
            }
            | Expr::Elvis {
                expr: lhs,
                fallback: rhs,
            }
            | Expr::SafeCall {
                receiver: lhs,
                call: rhs,
            }
            | Expr::Synchronized {
                lock: lhs,
                body: rhs,
            } => {
                stack.push((*lhs, next));
                stack.push((*rhs, next));
            }
            Expr::If {
                condition,
                then_branch,
                else_branch,
            } => {
                stack.push((*condition, next));
                stack.push((*then_branch, next));
                if let Some(e) = else_branch {
                    stack.push((*e, next));
                }
            }
            Expr::Loop { body: b, step, .. } => {
                stack.push((*b, next));
                if let Some(s) = step {
                    stack.push((*s, next));
                }
            }
            Expr::Try {
                body: b,
                catches,
                finally,
                ..
            } => {
                stack.push((*b, next));
                for c in catches.iter() {
                    stack.push((c.body, next));
                }
                if let Some(f) = finally {
                    stack.push((*f, next));
                }
            }
            Expr::Match {
                scrutinee, arms, ..
            } => {
                stack.push((*scrutinee, next));
                for a in arms.iter() {
                    if let Some(g) = a.guard {
                        stack.push((g, next));
                    }
                    stack.push((a.body, next));
                }
            }
            Expr::Call {
                receiver,
                args,
                outer,
                ..
            } => {
                if let Some(r) = receiver {
                    stack.push((*r, next));
                }
                if let Some(o) = outer {
                    stack.push((*o, next));
                }
                for &a in args.iter() {
                    stack.push((a, next));
                }
            }
            Expr::Lambda { body: b, .. } => stack.push((*b, next)),
            Expr::FieldAccess { receiver, .. } => stack.push((*receiver, next)),
            _ => {}
        }
    }
    (max_depth, found_leaf)
}

#[test]
fn java_lowering_survives_max_depth_nested_expressions_and_statements_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let d_expr = n - 3;
    let d_stmt = n - 3;
    let d_try = (n - 6) / 2;
    let cases: [(&str, String, usize); 12] = [
        (
            "parens",
            format!(
                "class C {{ int f() {{ return {}42{}; }} }}",
                "(".repeat(d_expr),
                ")".repeat(d_expr)
            ),
            2, // Java unwraps PAREN_EXPR, leaf 42 must survive in Return
        ),
        (
            "unary",
            format!(
                "class C {{ boolean f(boolean x) {{ return {}x; }} }}",
                "!".repeat(d_expr)
            ),
            d_expr,
        ),
        (
            "ternary",
            format!(
                "class C {{ int f(boolean c) {{ return {}42; }} }}",
                "c ? 0 : ".repeat(d_expr)
            ),
            d_expr,
        ),
        (
            "calls",
            format!(
                "class C {{ int f() {{ return {}42{}; }} }}",
                "g(".repeat(d_expr),
                ")".repeat(d_expr)
            ),
            d_expr,
        ),
        (
            "lambdas",
            format!(
                "class C {{ Object f() {{ return {}42; }} }}",
                "() -> ".repeat(d_expr)
            ),
            d_expr,
        ),
        (
            "assignments",
            format!(
                "class C {{ void f(int a) {{ {}42; }} }}",
                "a = ".repeat(d_expr)
            ),
            d_expr,
        ),
        (
            "while_stmts",
            format!(
                "class C {{ int f(boolean c) {{ {}return 42; }} }}",
                "while (c) ".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "blocks",
            format!(
                "class C {{ int f() {{ {}return 42;{} }} }}",
                "{ ".repeat(d_stmt),
                " }".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "if_else",
            format!(
                "class C {{ int f(boolean c) {{ {}return 42; }} }}",
                "if (c) ; else ".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "for_stmts",
            format!(
                "class C {{ int f() {{ {}return 42; }} }}",
                "for (;;) ".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "try_stmts",
            format!(
                "class C {{ int f() {{ {}return 42;{} }} }}",
                "try { ".repeat(d_try),
                " } finally { }".repeat(d_try)
            ),
            d_try,
        ),
        (
            "switch_stmts",
            format!(
                "class C {{ int f(int x) {{ {}return 42;{} }} }}",
                "switch (x) { default: ".repeat(d_stmt),
                " }".repeat(d_stmt)
            ),
            d_stmt,
        ),
    ];

    on_default_stack(move || {
        for (label, source, min_depth) in cases {
            let parse = parse_java(&source, ParseMode::Full);
            assert!(
                parse.errors().is_empty(),
                "{label}: test input must parse cleanly, got {:?}",
                parse.errors()
            );
            let (mut db, file) = TestDb::single_java(&source);
            db.seal_workspace();
            let funcs: Vec<_> = file_functions(db.db(), file)
                .into_iter()
                .filter(|f| matches!(f.owner(db.db()), BodyOwner::Member(_)))
                .collect();
            assert_eq!(funcs.len(), 1, "{label}: expected exactly method f");
            let body = function_body(db.db(), funcs[0]);
            assert!(
                body.source_map.diagnostics().is_empty(),
                "{label}: unexpected lowering diagnostics {:?}",
                body.source_map.diagnostics()
            );
            assert!(
                !body
                    .body
                    .exprs
                    .iter()
                    .any(|(_, e)| matches!(e, Expr::Missing)),
                "{label}: lowering dropped an expression as Missing"
            );
            let root = body.body.body_expr.expect("function body root");
            let (depth, found_leaf) =
                measure_reachable(&body.body, root, |b, id| match &b.exprs[id] {
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(42),
                    }) => true,
                    Expr::LocalRef(bid) => b.bindings[*bid].name.as_str() == "x",
                    Expr::Path(p) => p.segments.last().is_some_and(|s| s.as_str() == "x"),
                    _ => false,
                });
            assert!(
                depth >= min_depth,
                "{label}: reachable depth {depth} < expected {min_depth}"
            );
            assert!(
                found_leaf,
                "{label}: leaf expression did not survive lowering"
            );
        }
    });
}

#[test]
fn java_lowering_survives_deep_record_pattern_with_introduced_binding_on_default_stack() {
    let d = depth::MAX_DEPTH as usize - 5;
    let source = format!(
        "class C {{ int f(Object o) {{ if (o instanceof {}int leaf{}) return leaf; return 0; }} }}",
        "R(".repeat(d),
        ")".repeat(d)
    );
    on_default_stack(move || {
        let parse = parse_java(&source, ParseMode::Full);
        assert!(parse.errors().is_empty(), "{:?}", parse.errors());
        let (mut db, file) = TestDb::single_java(&source);
        db.seal_workspace();
        let funcs: Vec<_> = file_functions(db.db(), file)
            .into_iter()
            .filter(|f| matches!(f.owner(db.db()), BodyOwner::Member(_)))
            .collect();
        assert_eq!(funcs.len(), 1);
        let body = function_body(db.db(), funcs[0]);
        assert!(body.source_map.diagnostics().is_empty());
        assert!(
            !body
                .body
                .exprs
                .iter()
                .any(|(_, e)| matches!(e, Expr::Missing))
        );

        // Verify the Pat::Destructure chain reaches exact depth `d` and binds `leaf`.
        let root_pat = body
            .body
            .exprs
            .iter()
            .find_map(|(_, e)| match e {
                Expr::TypeCheck {
                    pattern: Some(p), ..
                } => Some(*p),
                _ => None,
            })
            .expect("instanceof pattern expression");
        let mut pat_depth = 0usize;
        let mut cur = root_pat;
        let leaf_binding = loop {
            match &body.body.pats[cur] {
                Pat::Destructure { fields, .. } => {
                    assert_eq!(fields.len(), 1);
                    pat_depth += 1;
                    cur = fields[0];
                }
                Pat::TypeTest {
                    binding: Some(b), ..
                }
                | Pat::Bind { binding: b, .. } => {
                    assert_eq!(body.body.bindings[*b].name.as_str(), "leaf");
                    break *b;
                }
                other => panic!("unexpected pattern node at depth {pat_depth}: {other:?}"),
            }
        };
        assert_eq!(
            pat_depth, d,
            "full record pattern chain must survive lowering"
        );

        // Verify `leaf` is introduced in scope and `return leaf;` resolves in BodyScopes
        // to `leaf_binding`.
        let root = body.body.body_expr.expect("function body root");
        let mut leaf_expr = None;
        let _ = measure_reachable(&body.body, root, |b, id| {
            if matches!(
                &b.exprs[id],
                Expr::Path(p) if p.segments.last().is_some_and(|s| s.as_str() == "leaf")
            ) {
                leaf_expr = Some(id);
                return true;
            }
            false
        });
        let leaf_expr = leaf_expr.expect("`return leaf;` reference must survive lowering");
        let scope = body
            .scopes
            .expr_scopes
            .get(&leaf_expr)
            .copied()
            .expect("scope recorded for `return leaf;`");
        assert!(
            body.scopes
                .bindings_named(scope, "leaf")
                .any(|(_, b)| b == leaf_binding),
            "introduced binding `leaf` must be visible in the `then` branch's BodyScopes"
        );
    });
}

#[test]
fn kotlin_lowering_survives_max_depth_nested_expressions_and_statements_on_default_stack() {
    let n = depth::MAX_DEPTH as usize;
    let d_expr = n - 3;
    let d_stmt = n - 4;
    let d_half = (n - 6) / 2;
    let cases: [(&str, String, usize); 10] = [
        (
            "parens",
            format!("fun f() = {}42{}\n", "(".repeat(d_expr), ")".repeat(d_expr)),
            0, // Kotlin unwraps parenthesized exprs, leaf 42 must survive
        ),
        (
            "unary",
            format!("fun f(x: Boolean) = {}x\n", "!".repeat(d_expr)),
            d_expr,
        ),
        (
            "elvis",
            format!("fun f(a: Int?) = {}42\n", "a ?: ".repeat(d_expr)),
            d_expr,
        ),
        (
            "calls",
            format!(
                "fun f() = {}42{}\n",
                "g(".repeat(d_expr),
                ")".repeat(d_expr)
            ),
            d_expr,
        ),
        (
            "indices",
            format!(
                "fun f(a: Any) = {}42{}\n",
                "a[".repeat(d_expr),
                "]".repeat(d_expr)
            ),
            d_expr,
        ),
        (
            "while_blocks",
            format!(
                "fun f(c: Boolean) {{\n{}val x = 42{}\n}}\n",
                "while (c) { ".repeat(d_stmt),
                " }".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "if_else",
            format!(
                "fun f(c: Boolean): Int = {}42\n",
                "if (c) 0 else ".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "lambdas",
            format!(
                "fun f() = {}42{}\n",
                "{ ".repeat(d_stmt),
                " }".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "try_exprs",
            format!(
                "fun f(): Int = {}42{}\n",
                "try { ".repeat(d_stmt),
                " } finally { }".repeat(d_stmt)
            ),
            d_stmt,
        ),
        (
            "when_exprs",
            format!(
                "fun f(x: Int): Int = {}42{}\n",
                "when (x) { else -> ".repeat(d_half),
                " }".repeat(d_half)
            ),
            d_half,
        ),
    ];

    on_default_stack(move || {
        for (label, source, min_depth) in cases {
            let parse = parse_kotlin(&source, ParseMode::Full);
            assert!(
                parse.errors().is_empty(),
                "{label}: test input must parse cleanly, got {:?}",
                parse.errors()
            );
            let (mut db, file) = TestDb::single_kotlin(&source);
            db.seal_workspace();
            let funcs = file_functions(db.db(), file);
            assert_eq!(funcs.len(), 1, "{label}: expected exactly fun f");
            let body = function_body(db.db(), funcs[0]);
            assert!(
                body.source_map.diagnostics().is_empty(),
                "{label}: unexpected lowering diagnostics {:?}",
                body.source_map.diagnostics()
            );
            assert!(
                !body
                    .body
                    .exprs
                    .iter()
                    .any(|(_, e)| matches!(e, Expr::Missing)),
                "{label}: lowering dropped an expression as Missing"
            );
            let root = body.body.body_expr.expect("function body root");
            let (depth, found_leaf) =
                measure_reachable(&body.body, root, |b, id| match &b.exprs[id] {
                    Expr::Literal(Literal {
                        kind: LiteralKind::Int(42),
                    }) => true,
                    Expr::LocalRef(bid) => b.bindings[*bid].name.as_str() == "x",
                    Expr::Path(p) => p.segments.last().is_some_and(|s| s.as_str() == "x"),
                    _ => false,
                });
            assert!(
                depth >= min_depth,
                "{label}: reachable depth {depth} < expected {min_depth}"
            );
            assert!(
                found_leaf,
                "{label}: leaf expression did not survive lowering"
            );
        }
    });
}
