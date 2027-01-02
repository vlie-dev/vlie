// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Stack-safety coverage for jumps inside generated Kotlin bodies.

use rowan::{TextRange, TextSize};
use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::{WalkStep, file_functions, function_body, walk_body};
use vlie_runtime::depth;
use vlie_test_mocks::TestDb;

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
                        && matches!(body.body.exprs[expr], vlie_hir_queries::Expr::Return { .. })
                        && body.source_map.expr_range_at(
                            expr,
                            vlie_hir_queries::body_base_offset(db.db(), function),
                        ) == range
                    {
                        assert!(level > depth::MAX_DEPTH);
                        reached = true;
                    }
                }
                WalkStep::Exit(_) => level -= 1,
            });
            assert!(reached, "the innermost return must survive lowering");
            drop(body);
            vlie_inference_bodies::inference(db.db(), function);
            std::thread::scope(|scope| {
                let db = &mut db;
                std::thread::Builder::new()
                    .name("flow-jump-analysis".into())
                    .spawn_scoped(scope, move || {
                        let function = file_functions(db.db(), file)[0];
                        let diagnostics = vlie_cfg_queries::flow_diagnostics(db.db(), function);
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

fn disallowed_return_texts(source: &str) -> Vec<(usize, String)> {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let mut hits = Vec::new();
    for func in file_functions(db.db(), file) {
        for diag in vlie_cfg_queries::flow_diagnostics(db.db(), func).iter() {
            if diag.kind == DiagnosticKind::KReturnNotAllowed {
                let start: usize = diag.range.start().into();
                let end: usize = diag.range.end().into();
                let raw = &source[start..end];
                let trimmed = raw.trim_start();
                let sig_start = start + (raw.len() - trimmed.len());
                let line = source[..sig_start].bytes().filter(|&b| b == b'\n').count() + 1;
                hits.push((line, trimmed.trim_end().to_string()));
            }
        }
    }
    hits.sort();
    hits
}

#[test]
fn inline_capture_shapes_report_exact_three_lines_without_false_positives() {
    let source = r#"infix fun Function1<Int, Unit>.noInlineExt(p: Int) {}

inline infix fun Function1<Int, Unit>.inlineExt2(p: Int) {
    {
        noInlineExt(11)
        this.noInlineExt(11)
        this noInlineExt 11
        this
    }()
}

inline fun Function1<Int, Unit>.inlineExt() {
    {
        inlineExt2(1)
        this.inlineExt2(1)
        this inlineExt2 1
        this(11)
    }()
}

inline fun inlineFunWithInvoke(s: (p: Int) -> Unit) {
    {
        s(11)
        s.invoke(11)
        s invoke 11
    }()
}

inline fun inlineFunWithInvokeNonInline(noinline s: (p: Int) -> Unit) {
    {
        s(11)
        s.invoke(11)
        s invoke 11
    }()
}
"#;
    assert_eq!(
        disallowed_return_texts(source),
        vec![
            (23, "s".to_string()),
            (24, "s".to_string()),
            (25, "s".to_string()),
        ]
    );
}

#[test]
fn generic_and_unresolved_callees_do_not_reject_inlinable_param_forwarding() {
    let source = r#"inline fun <T> id(x: T): T = x
inline fun acceptAny(x: Any) {}
class Box<T> {
    inline fun take(x: T) {}
}
inline fun genericForward(box: Box<() -> Unit>, block: () -> Unit) {
    {
        id(block)
        acceptAny(block)
        box.take(block)
        unknownCall(block)
    }()
}
"#;
    assert_eq!(
        disallowed_return_texts(source),
        Vec::<(usize, String)>::new()
    );
}

#[test]
fn infix_extension_function_param_anchors_on_identifier() {
    let source = r#"inline fun infixExt(block: Int.(Int) -> Unit) {
    {
        1 block 2
    }()
}
"#;
    assert_eq!(
        disallowed_return_texts(source),
        vec![(3, "block".to_string())]
    );
}

#[test]
fn inline_param_fixtures_carry_fresh_kotlinc_verdicts() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let fixtures = [
        "tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_invoke_in_standalone_lambda.kt",
        "tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_invoke_in_inline_context.kt",
        "tests/diagnostics/kotlin/19-control-flow-jumps/ReturnNotAllowed_invoke_inline_setter_param.kt",
    ];
    let mut mismatches = Vec::new();
    for rel in fixtures {
        let bytes = std::fs::read(root.join(rel)).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        let verdict_line = text
            .lines()
            .find_map(|line| {
                vlie_fixtures::fixture_header_line(line).filter(|(k, _)| *k == "verdict")
            })
            .map(|(_, v)| v)
            .unwrap_or_else(|| panic!("{rel} missing //! verdict: header"));
        let verdict = vlie_fixtures::Verdict::parse(verdict_line).unwrap();
        let actual = vlie_fixtures::fixture_source_hash(&bytes);
        if verdict.source_hash != actual {
            mismatches.push(format!(
                "{rel}: recorded={} actual={actual}",
                verdict.source_hash
            ));
        }
    }
    assert!(
        mismatches.is_empty(),
        "stale verdicts:\n{}",
        mismatches.join("\n")
    );
}
