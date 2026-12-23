// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stack-safety coverage for jumps inside generated Kotlin bodies.

use rowan::{TextRange, TextSize};
use vlie_common::{DiagnosticKind, depth};
use vlie_hir::{WalkStep, file_functions, function_body, walk_body};
use vlie_salsa::TestDb;

#[test]
fn deeply_nested_return_is_checked_on_the_default_stack() {
    // Each source loop contributes the loop, its synthetic test block,
    // and the source block to the HIR path. A recovered annotation argument
    // is a HIR child of the annotated expression and has no CFG evaluation.
    let nesting = depth::MAX_DEPTH as usize * 2 / 3;
    let prefix = format!(
        "fun f(flag: Boolean) {{\n\
         val value = @Mark({{ {}",
        "while (flag) {".repeat(nesting),
    );
    let keyword = "return";
    let range = TextRange::at(TextSize::of(prefix.as_str()), TextSize::of(keyword));
    let source = format!("{prefix}{keyword}{}}}) 0\n}}", "}".repeat(nesting));

    // Warm the upstream models on an analysis worker stack. Only the flow
    // query under test runs on a thread with the default stack size.
    std::thread::Builder::new()
        .stack_size(depth::stack_size())
        .spawn(move || {
            let (mut db, file) = TestDb::single_kotlin(&source);
            let function = file_functions(db.db(), file)[0];
            let body = function_body(db.db(), function);
            let mut level = 0;
            let mut reached = false;
            walk_body(&body.body, |step| match step {
                WalkStep::Enter(node) => {
                    level += 1;
                    if let Some(expr) = node.as_expr()
                        && matches!(body.body.exprs[expr], vlie_hir::Expr::Return { .. })
                        && body.source_map.expr_range(expr) == range
                    {
                        assert!(level > depth::MAX_DEPTH);
                        reached = true;
                    }
                }
                WalkStep::Exit(_) => level -= 1,
            });
            assert!(reached, "the innermost return must survive lowering");
            drop(body);
            vlie_infer::inference(db.db(), function);
            std::thread::scope(|scope| {
                let db = &mut db;
                std::thread::Builder::new()
                    .name("flow-jump-analysis".into())
                    .spawn_scoped(scope, move || {
                        let function = file_functions(db.db(), file)[0];
                        let diagnostics = vlie_cfg::flow_diagnostics(db.db(), function);
                        let returns: Vec<_> = diagnostics
                            .iter()
                            .filter(|diagnostic| {
                                diagnostic.kind == DiagnosticKind::KReturnNotAllowed
                            })
                            .map(|diagnostic| diagnostic.range)
                            .collect();
                        assert_eq!(returns, [range]);
                    })
                    .unwrap()
                    .join()
                    .unwrap();
            });
        })
        .unwrap()
        .join()
        .unwrap();
}
