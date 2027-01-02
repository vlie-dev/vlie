// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;
use vlie_hir_queries::Expr;
use vlie_salsa::TestDb;
use vlie_type_model::TypeKind;

fn infer_function(source: &str, name: &str) -> (Vec<DiagnosticKind>, Vec<String>) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find(|func| {
            func.function_item(db, vlie_item_tree::queries::item_tree(db, file))
                .is_some_and(|item| item.name.as_str() == name)
        })
        .expect("target function");
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let diags = result.diagnostics.iter().map(|d| d.kind).collect();
    let mut refs: Vec<_> = body
        .body
        .exprs
        .iter()
        .filter(|(_, expr)| matches!(expr, Expr::MethodRef { .. }))
        .filter_map(|(expr, _)| {
            let range = body.source_map.expr_source(expr)?.as_ref()?.range_in_body();
            let ty = result.expr_types.get(expr)?;
            let label = match ty.kind(db) {
                TypeKind::Applied { base, .. } => {
                    let fqn = base.fqn(db);
                    format!("{}.{}", fqn.package, fqn.class_path.join("."))
                }
                TypeKind::Function { .. } => "Function".to_string(),
                TypeKind::Error => "Error".to_string(),
                other => format!("{other:?}"),
            };
            Some((range.start(), label))
        })
        .collect();
    refs.sort_by_key(|(start, _)| *start);
    (diags, refs.into_iter().map(|(_, ty)| ty).collect())
}

#[test]
fn non_trailing_vararg_and_defaults_resolve_cleanly() {
    let source = r#"
package p

fun nonTrail(vararg xs: Int, suffix: String): String = suffix
fun optTrail(vararg xs: Int, suffix: String = ""): String = suffix

fun test() {
    val a: (IntArray, String) -> String = ::nonTrail
    val b: (IntArray, String) -> String = ::optTrail
    val c: (IntArray) -> String = ::optTrail
    val d: (Int, Int) -> String = ::optTrail
}
"#;
    let (diags, refs) = infer_function(source, "test");
    assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
    assert_eq!(refs, vec!["Function", "Function", "Function", "Function"]);
}

#[test]
fn local_generic_function_resolves_and_local_val_is_not_function() {
    let source = r#"
package p

fun test() {
    fun <T> localId(x: T): T = x
    val ok: (Int) -> Int = ::localId
    fun <T : Number> bounded(x: T): T = x
    val withBound: (Int) -> Int = ::bounded
    val f = { x: Int -> x }
    val bad: (Int) -> Int = ::f
}
"#;
    let (diags, refs) = infer_function(source, "test");
    assert!(diags.is_empty(), "unexpected diagnostics: {diags:?}");
    assert_eq!(refs, vec!["Function", "Function", "Error"]);
}

#[test]
fn private_constructor_is_inaccessible_and_inner_constructor_attaches_outer() {
    let source = r#"
package p

class Secret private constructor(val x: Int)
class Outer(val tag: String) {
    inner class Inner(val x: Int)
    class Nested(val x: Int)
}

fun test(outer: Outer) {
    val a: (Outer, Int) -> Outer.Inner = Outer::Inner
    val b: (Int) -> Outer.Inner = outer::Inner
    val c: (Int) -> Outer.Nested = Outer::Nested
    val hidden: (Int) -> Secret = ::Secret
}
"#;
    let (diags, refs) = infer_function(source, "test");
    assert_eq!(diags, vec![DiagnosticKind::KInvisibleReference]);
    assert_eq!(refs, vec!["Function", "Function", "Function", "Error"]);
}

#[test]
fn ambiguity_emits_k06008_and_overloaded_call_emits_k11003() {
    let source = r#"
package p

interface Alpha
interface Beta
class Both : Alpha, Beta
class One
class Two
class Three
class Four

fun amb(x: Alpha) {}
fun amb(x: Beta) {}
fun over(x: One): One = x
fun over(x: Two): Two = x
fun take(f: (Three) -> One) {}
fun take(f: (Four) -> One) {}

fun test() {
    val a: (Both) -> Unit = ::amb
    take(::over)
}
"#;
    let (diags, _) = infer_function(source, "test");
    assert!(
        diags.contains(&DiagnosticKind::KOverloadResolutionAmbiguity),
        "expected K06008 for ambiguous callable reference, got {diags:?}"
    );
    assert!(
        diags.contains(&DiagnosticKind::KInapplicableCandidate),
        "expected K11003 for inapplicable overloaded callable reference arg, got {diags:?}"
    );
}

#[test]
fn winner_finalization_adapts_ordinary_and_generic_callable_refs() {
    let source = r#"
package p

fun nonUnit(x: Int): String = "$x"
fun withDefault(x: Int, y: Int = 0): String = "$x:$y"
fun takeUnit(f: (Int) -> Unit) {}
fun <R> pick(f: (Int) -> R): Int = 1
fun <R> pick(f: (Int, Int) -> R): String = ""

fun test(): String {
    takeUnit(::nonUnit)
    return pick(::withDefault)
}
"#;
    let (diags, refs) = infer_function(source, "test");
    assert!(diags.is_empty(), "expected no diagnostics, got {diags:?}");
    assert_eq!(refs, vec!["Function", "Function"]);
}
