// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed inference and target-resolution tests for Kotlin argument mapping
//! (named arguments, omitted/inherited defaults, non-trailing varargs and
//! spreads, trailing lambdas, local functions, extension `invoke`, and
//! operator conventions).

use vlie_hir_queries::{DefKind, Expr};
use vlie_salsa::{Db, SourceFile};
use vlie_test_mocks::TestDb;

fn find_expr<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    source: &str,
    text: &str,
) -> (
    vlie_hir_queries::FunctionLoc<'db>,
    vlie_hir_queries::ExprId<'db>,
) {
    let end = source.rfind(text).expect("expression text") + text.len();
    let spells =
        |range: std::ops::Range<usize>| range.end == end && source[range].trim_start() == text;
    vlie_hir_queries::file_functions(db, file)
        .into_iter()
        .find_map(|func| {
            let hir = vlie_hir_queries::function_body(db, func);
            let (_, &expr) = hir.source_map.expr_sources().find(|(ptr, _)| {
                spells(
                    ptr.file_range(vlie_hir_queries::body_base_offset(db, func))
                        .into(),
                )
            })?;
            Some((func, expr))
        })
        .unwrap_or_else(|| panic!("`{text}` lowers to no expression"))
}

fn display_expr_type(source: &str, text: &str) -> String {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let (func, expr) = find_expr(db, file, source, text);
    let result = vlie_inference_bodies::inference(db, func);
    let ty = result
        .expr_types
        .get(expr)
        .unwrap_or_else(|| panic!("no inferred type for `{text}`"));
    vlie_inference_bodies::TypePrinter::new(db).display_type(ty)
}

fn display_lambda_it_type(source: &str, lambda_text: &str) -> String {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let (func, expr) = find_expr(db, file, source, lambda_text);
    let result = vlie_inference_bodies::inference(db, func);
    let ty = result
        .implicit_lambda_param(expr, db)
        .unwrap_or_else(|| panic!("no implicit `it` type for `{lambda_text}`"));
    vlie_inference_bodies::TypePrinter::new(db).display_type(ty)
}

fn resolved_target_owner_and_params(source: &str, call_text: &str) -> (String, Vec<String>) {
    let (mut db, file) = TestDb::single_kotlin(source);
    db.seal_workspace();
    let db = db.db();
    let (func, expr) = find_expr(db, file, source, call_text);
    let result = vlie_inference_bodies::inference(db, func);
    let def = result
        .operator_resolutions_of(expr)
        .next()
        .or_else(|| result.call_resolutions.get(expr))
        .unwrap_or_else(|| panic!("no call resolution for `{call_text}`"));
    let DefKind::Function(called) = def.kind else {
        panic!("expected function resolution for `{call_text}`");
    };
    let owner = called
        .owner
        .fqn(db)
        .class_path
        .last()
        .expect("owner class name")
        .to_string();
    let member = vlie_declaration_index::type_decl(db, called.owner)
        .member(db, called.index)
        .expect("resolved member");
    let vlie_declaration_types::MemberDeclKind::Method { params, .. } = member.kind else {
        panic!("expected method member for `{call_text}`");
    };
    let param_names = params.iter().map(|p| p.name.to_string()).collect();
    (owner, param_names)
}

#[test]
fn trailing_lambda_after_named_arg_and_default_types_implicit_it() {
    let source = r#"
fun foo(a: Int = 0, b: String = "", block: (String) -> Int): Int = block(b) + a

fun use(): Int = foo(a = 1) { it.length }
"#;
    assert_eq!(display_lambda_it_type(source, "{ it.length }"), "String");
    assert_eq!(display_expr_type(source, "foo(a = 1) { it.length }"), "Int");
}

#[test]
fn expected_type_reaches_named_argument_past_omitted_default() {
    let source = r#"
class Box<T>
fun <T> emptyBox(): Box<T> = Box()
fun pick(a: Int = 0, items: Box<String>, b: Int = 1): Int = a + b

fun use(): Int = pick(items = emptyBox())
"#;
    assert_eq!(display_expr_type(source, "emptyBox()"), "Box<String>");
}

#[test]
fn local_function_reordered_named_callback_types_implicit_it() {
    let source = r#"
fun use(): Int {
    fun local(a: Int = 0, block: (String) -> Int): Int = a + block("hi")
    return local(block = { it.length }, a = 1)
}
"#;
    assert_eq!(display_lambda_it_type(source, "{ it.length }"), "String");
    assert_eq!(
        display_expr_type(source, "local(block = { it.length }, a = 1)"),
        "Int"
    );
}

#[test]
fn local_vararg_function_rejects_mismatched_argument_type() {
    let source = r#"
fun pick(s: String): String = s

fun use(): String {
    fun pick(vararg xs: Int): Int = xs.size
    return pick("hello")
}
"#;
    assert_eq!(display_expr_type(source, "pick(\"hello\")"), "String");
    let (_, params) = resolved_target_owner_and_params(source, "pick(\"hello\")");
    assert_eq!(params, vec!["s".to_string()]);
}

#[test]
fn inherited_default_override_resolves_to_derived_and_types_trailing_lambda() {
    let source = r#"
open class Base {
    open fun compute(x: Int = 1, block: (String) -> Int = { it.length }): Int = x + block("a")
}

class Derived : Base() {
    override fun compute(x: Int, block: (String) -> Int): Int = x + block("b")
}

fun use(d: Derived): Int {
    val a = d.compute()
    val b = d.compute { it.length }
    return a + b
}
"#;
    let (owner_a, params_a) = resolved_target_owner_and_params(source, "d.compute()");
    assert_eq!(owner_a, "Derived");
    assert_eq!(params_a, vec!["x".to_string(), "block".to_string()]);

    let (owner_b, _) = resolved_target_owner_and_params(source, "d.compute { it.length }");
    assert_eq!(owner_b, "Derived");
    assert_eq!(display_lambda_it_type(source, "{ it.length }"), "String");
}

#[test]
fn function_type_invoke_falls_back_to_extension_when_builtin_is_inapplicable() {
    let source = r#"
fun ((Int) -> String).invoke(s: String): Int = s.length

fun use(f: (Int) -> String): Int {
    val a = f.invoke(1)
    val b = f.invoke("hello")
    return a.length + b
}
"#;
    assert_eq!(display_expr_type(source, "f.invoke(1)"), "String");
    assert_eq!(display_expr_type(source, "f.invoke(\"hello\")"), "Int");
    let (_, params) = resolved_target_owner_and_params(source, "f.invoke(\"hello\")");
    assert_eq!(params, vec!["$this$invoke".to_string(), "s".to_string()]);
}

#[test]
fn spread_selects_vararg_overload_over_scalar_overload() {
    let source = r#"
fun choose(x: Int): String = ""
fun choose(vararg xs: Int): Int = xs.size

fun use(ints: IntArray): Int {
    val a = choose(1)
    val b = choose(*ints)
    return a.length + b
}
"#;
    assert_eq!(display_expr_type(source, "choose(1)"), "String");
    assert_eq!(display_expr_type(source, "choose(*ints)"), "Int");
    let (_, scalar_params) = resolved_target_owner_and_params(source, "choose(1)");
    assert_eq!(scalar_params, vec!["x".to_string()]);
    let (_, vararg_params) = resolved_target_owner_and_params(source, "choose(*ints)");
    assert_eq!(vararg_params, vec!["xs".to_string()]);
}

#[test]
fn operator_selection_consumes_mapping_rejection_and_non_trailing_vararg() {
    let source = r#"
class Grid {
    operator fun get(vararg idx: Int, scale: Int = 1): Int = idx.size * scale
    operator fun set(vararg idx: Int, scale: Int = 1, value: Int) {}
}

class Num(val n: Int) {
    operator fun get(a: Int, b: Int): String = ""
}

operator fun Num.get(a: Int): Int = n + a

fun use(grid: Grid, num: Num): Int {
    grid[1, 2] = 5
    val g = grid[1, 2]
    val p = num[3]
    return g + p
}
"#;
    assert_eq!(display_expr_type(source, "grid[1, 2]"), "Int");
    let (grid_owner, grid_params) = resolved_target_owner_and_params(source, "grid[1, 2]");
    assert_eq!(grid_owner, "Grid");
    assert_eq!(grid_params, vec!["idx".to_string(), "scale".to_string()]);

    assert_eq!(display_expr_type(source, "num[3]"), "Int");
    let (_, num_params) = resolved_target_owner_and_params(source, "num[3]");
    assert_eq!(num_params, vec!["$this$get".to_string(), "a".to_string()]);
}

#[test]
fn bytecode_kotlin_metadata_named_arguments_resolve_class_file_member() {
    use std::{path::Path, sync::Arc};
    use vlie_salsa::{ClasspathInput, DeclOrigin, JarEntry};

    let source = "package p\nfun make() = com.example.DataPoint(y = 2.0, x = 1.0)\n";
    let (mut db, file) = TestDb::single_kotlin(source);
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vlie-binary-library-tests/tests/fixtures");
    let jars = ["java-fixtures.jar", "kotlin-fixtures.jar"].map(|name| {
        let path = fixtures.join(name);
        let content = std::fs::read(&path).expect("fixture jar");
        let hash = vlie_core::ContentHash::of_bytes(&content);
        JarEntry::new(path, *hash.as_bytes())
    });
    let classpath = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let func = vlie_hir_queries::file_functions(db, file)[0];
    let body = vlie_hir_queries::function_body(db, func);
    let result = vlie_inference_bodies::inference(db, func);
    let call_expr = body
        .body
        .exprs
        .iter()
        .find_map(|(id, expr)| matches!(expr, Expr::Call { .. }).then_some(id))
        .expect("DataPoint constructor call");
    let def = result
        .constructor_resolution(call_expr)
        .expect("resolved bytecode DataPoint constructor");
    let DefKind::Constructor(member) = def.kind else {
        panic!("expected bytecode constructor");
    };
    assert_eq!(member.owner.origin(db), DeclOrigin::Bytecode);
    assert_eq!(
        vlie_inference_bodies::TypePrinter::new(db)
            .display_type(result.expr_types.get(call_expr).expect("call type")),
        "DataPoint"
    );
}
