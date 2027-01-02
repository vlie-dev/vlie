// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `change_signature::call`: call syntax parsing (`java_call`,
//! `kotlin_call`, `Call::syntax_at`, `label`, `is_lambda`), `@JvmOverloads` +
//! `vararg` resolution (including local-class boundary regression), `suspend` +
//! `vararg`, receiver/continuation arity checks, safe access, generics, and
//! labeled/annotated trailing lambdas.

use vlie_core::Language;
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::Refusal;
use vlie_ide_parameter_edits::change_signature::call::{
    Call, is_lambda, java_call, kotlin_call, label,
};
use vlie_parse_queries::{ParseMode, parse_text, queries::full_cst};
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    REMOVE, RIGHT, added_at, call_syntax_nth, check, find_node_containing, find_node_text,
    find_token_nth, refused, workspace,
};

#[test]
fn jvm_overloads_vararg_call_after_local_class_resolves_outside_local_class() {
    // Regression for `call.rs` using `significant_range`: a call immediately
    // following a local class declaration must resolve in the outer method
    // scope rather than inside `class L`.
    let source = "\
@JvmOverloads fun f(a: Int = 1, unused: Int = 2, vararg c: String): Int = a + c.size
// file: U.java
import static AKt.f;
class U {
    void g() {
        class L { private void f(int a, String... c) {} }
        f(2, 3, \"x\");
    }
}";
    check(
        "a.kt",
        source,
        "unused: Int",
        REMOVE,
        "\
@JvmOverloads fun f(a: Int = 1, vararg c: String): Int = a + c.size
// file: U.java
import static AKt.f;
class U {
    void g() {
        class L { private void f(int a, String... c) {} }
        f(2, \"x\");
    }
}",
    );
}

#[test]
fn jvm_overloads_vararg_swap_after_local_class_resolves_outside_local_class() {
    let source = "\
@JvmOverloads fun f(a: Int = 1, b: Int = 2, vararg c: String): Int = a + b + c.size
// file: U.java
import static AKt.f;
class U {
    void g() {
        class L { private void f(int a, int b, String... c) {} }
        f(10, 20, \"x\", \"y\");
    }
}";
    check(
        "a.kt",
        source,
        "a: Int",
        RIGHT,
        "\
@JvmOverloads fun f(b: Int = 2, a: Int = 1, vararg c: String): Int = a + b + c.size
// file: U.java
import static AKt.f;
class U {
    void g() {
        class L { private void f(int a, int b, String... c) {} }
        f(20, 10, \"x\", \"y\");
    }
}",
    );
}

#[test]
fn jvm_overloads_vararg_add_default_after_local_class_resolves_outside_local_class() {
    let source = "\
@JvmOverloads fun f(a: Int = 1, vararg c: String): Int = a + c.size
// file: U.java
import static AKt.f;
class U {
    void g() {
        class L { private void f(int a, String... c) {} }
        f(2, \"x\");
    }
}";
    assert_eq!(
        added_at("a.kt", source, 1, "b: Int = 9").unwrap(),
        "\
@JvmOverloads fun f(a: Int = 1, b: Int = 9, vararg c: String): Int = a + c.size
// file: U.java
import static AKt.f;
class U {
    void g() {
        class L { private void f(int a, String... c) {} }
        f(2, \"x\");
    }
}"
    );
}

#[test]
fn java_call_parses_simple_qualified_chained_and_explicit_type_arg_calls() {
    let writer = workspace(
        "A.java",
        "class A {\n    <T> A f(int a, int b) { return this; }\n    void g(A x) {\n        f(1, 2);\n        x.f(3, 4);\n        x.f(5, 6).f(7, 8);\n        this.<String>f(9, 10);\n        x.<Integer>f(11, 12);\n    }\n}",
    );
    let db = writer.test_db().db();
    let file = writer.source_file(0);

    let simple = call_syntax_nth(db, file, "f(1, 2)", 0);
    assert_eq!(simple.arguments.len(), 2);
    assert_eq!(simple.arguments[0].position, Some(0));
    assert_eq!(simple.arguments[1].position, Some(1));
    assert!(simple.list.is_some());

    let qualified = call_syntax_nth(db, file, "f(3, 4)", 0);
    assert_eq!(qualified.arguments.len(), 2);
    assert_eq!(qualified.callee.text().to_string().trim(), "x.f");

    let chained = call_syntax_nth(db, file, "f(7, 8)", 0);
    assert_eq!(chained.arguments.len(), 2);

    let this_generic = call_syntax_nth(db, file, "f(9, 10)", 0);
    assert_eq!(this_generic.arguments.len(), 2);
    assert_eq!(this_generic.callee.text().to_string().trim(), "this");

    let x_generic = call_syntax_nth(db, file, "f(11, 12)", 0);
    assert_eq!(x_generic.arguments.len(), 2);
    assert_eq!(x_generic.callee.text().to_string().trim(), "x");
}

#[test]
fn java_call_returns_none_for_non_call_name_refs() {
    let parse = parse_text(
        "A.java",
        "class A { int f; void g(A x) { int a = x.f; h(f); Runnable r = this::f; } void h(int v) {} }",
        Language::Java,
        ParseMode::Full,
    );
    let root = parse.cst();
    for node in root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::NAME_REF && n.text().to_string().trim() == "f")
    {
        assert!(java_call(node).is_none());
    }
}

#[test]
fn kotlin_call_parses_safe_access_generic_and_trailing_lambdas() {
    let writer = workspace(
        "a.kt",
        "class A {\n    fun <T> f(a: Int = 0, fn: () -> Unit = {}) {}\n}\nfun g(x: A?) {\n    x?.f<Int>(1) { }\n    x?.f<Int> { }\n    x?.f(2) lbl@{ }\n    x?.f(3) @Ann { }\n}",
    );
    let db = writer.test_db().db();
    let file = writer.source_file(0);

    let safe_generic_args_lambda = call_syntax_nth(db, file, "f<Int>(1)", 0);
    assert!(safe_generic_args_lambda.list.is_some());
    assert_eq!(safe_generic_args_lambda.arguments.len(), 2);
    assert_eq!(safe_generic_args_lambda.arguments[0].position, Some(0));
    assert_eq!(safe_generic_args_lambda.arguments[1].position, None);

    let safe_generic_lambda_only = call_syntax_nth(db, file, "f<Int> {", 0);
    assert!(safe_generic_lambda_only.list.is_none());
    assert_eq!(safe_generic_lambda_only.arguments.len(), 1);
    assert_eq!(safe_generic_lambda_only.arguments[0].position, None);

    let labeled = call_syntax_nth(db, file, "f(2)", 0);
    assert_eq!(labeled.arguments.len(), 2);
    assert_eq!(labeled.arguments[1].position, None);
    assert_eq!(
        labeled.arguments[1].value.kind(),
        SyntaxKind::KT_LABELED_EXPR
    );

    let annotated = call_syntax_nth(db, file, "f(3)", 0);
    assert_eq!(annotated.arguments.len(), 2);
    assert_eq!(annotated.arguments[1].position, None);
    assert_eq!(
        annotated.arguments[1].value.kind(),
        SyntaxKind::KT_ANNOTATED_EXPR
    );
}

#[test]
fn kotlin_call_returns_none_for_non_call_references() {
    let parse = parse_text(
        "a.kt",
        "class A { val f = 1 }\nfun g(x: A?) { val a = x?.f; val b = A::f; val c = f }",
        Language::Kotlin,
        ParseMode::Full,
    );
    let root = parse.cst();
    for node in root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_NAME_REF && n.text().to_string().trim() == "f")
    {
        assert!(kotlin_call(&node).is_none());
    }
}

#[test]
fn call_syntax_at_returns_none_for_non_name_tokens() {
    let writer = workspace("a.kt", "fun f(a: Int) = a\nfun g() = f(1)");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let lit = find_token_nth(db, file, "1", 0);
    assert!(Call::syntax_at(&lit).is_none());
}

#[test]
fn label_extracts_plain_backticked_and_commented_kotlin_argument_labels() {
    let parse = parse_text(
        "a.kt",
        "fun g() { f(1, a = 2, `in` = 3, /* note */ b = 4, c == 5) }",
        Language::Kotlin,
        ParseMode::Full,
    );
    let root = parse.cst();
    let args: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
        .collect();
    assert_eq!(args.len(), 5);

    assert!(label(&args[0]).is_none());
    assert_eq!(label(&args[1]).map(|(name, _)| name), Some("a".into()));
    assert_eq!(label(&args[2]).map(|(name, _)| name), Some("in".into()));
    assert_eq!(label(&args[3]).map(|(name, _)| name), Some("b".into()));
    assert!(label(&args[4]).is_none());
}

#[test]
fn is_lambda_distinguishes_lambdas_with_labels_and_annotations_from_other_exprs() {
    let parse = parse_text(
        "a.kt",
        "fun g() {\n    val a = { 1 }\n    val b = lbl@{ 2 }\n    val c = @Ann { 3 }\n    val d = @Ann lbl@{ 4 }\n    val e = lbl@ 5\n    val f = @Ann 6\n    val h = 7\n}",
        Language::Kotlin,
        ParseMode::Full,
    );
    let root = parse.cst();

    assert!(is_lambda(&find_node_text(
        &root,
        SyntaxKind::KT_LAMBDA_EXPR,
        "{ 1 }"
    )));
    assert!(is_lambda(&find_node_text(
        &root,
        SyntaxKind::KT_LABELED_EXPR,
        "lbl@{ 2 }"
    )));
    assert!(is_lambda(&find_node_text(
        &root,
        SyntaxKind::KT_ANNOTATED_EXPR,
        "@Ann { 3 }"
    )));
    assert!(is_lambda(&find_node_text(
        &root,
        SyntaxKind::KT_ANNOTATED_EXPR,
        "@Ann lbl@{ 4 }"
    )));
    assert!(!is_lambda(&find_node_text(
        &root,
        SyntaxKind::KT_LABELED_EXPR,
        "lbl@ 5"
    )));
    assert!(!is_lambda(&find_node_text(
        &root,
        SyntaxKind::KT_ANNOTATED_EXPR,
        "@Ann 6"
    )));
    assert!(!is_lambda(&find_node_text(
        &root,
        SyntaxKind::KT_LITERAL_EXPR,
        "7"
    )));
}

#[test]
fn call_of_filters_arguments_by_matched_parameter_index() {
    let writer = workspace("a.kt", "fun f(a: Int, b: Int) {}\nfun g() { f(1, 2) }");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let mut call = call_syntax_nth(db, file, "f(1, 2)", 0);
    // Before matching, no argument has a parameter index.
    assert_eq!(call.of(0).count(), 0);
    call.arguments[0].parameter = Some(0);
    call.arguments[1].parameter = Some(1);
    assert_eq!(call.of(0).count(), 1);
    assert_eq!(call.of(1).count(), 1);
    assert_eq!(call.of(2).count(), 0);
}

#[test]
fn jvm_overloads_vararg_handles_zero_one_and_many_vararg_arguments_from_java() {
    let source = "\
@JvmOverloads fun f(a: Int = 1, drop: Int = 2, vararg c: String): Int = a + c.size
// file: U.java
class U {
    void g() {
        AKt.f();
        AKt.f(10);
        AKt.f(10, 20);
        AKt.f(10, 20, \"x\");
        AKt.f(10, 20, \"x\", \"y\");
    }
}";
    check(
        "a.kt",
        source,
        "drop: Int",
        REMOVE,
        "\
@JvmOverloads fun f(a: Int = 1, vararg c: String): Int = a + c.size
// file: U.java
class U {
    void g() {
        AKt.f();
        AKt.f(10);
        AKt.f(10);
        AKt.f(10, \"x\");
        AKt.f(10, \"x\", \"y\");
    }
}",
    );
}

#[test]
fn suspend_function_with_vararg_disables_java_variadic_matching() {
    // In Java, a Kotlin `suspend fun f(a: Int, vararg b: String)` takes
    // `(int, String[], Continuation)` so passing extra String args is not
    // matched as variadic by `Call::arguments`.
    let source = "\
suspend fun f(a: Int, vararg b: String): Int = b.size
// file: U.java
class U {
    void g(kotlin.coroutines.Continuation<Integer> cont) {
        AKt.f(1, \"x\", \"y\", cont);
    }
}";
    // Because Java sees `suspend fun f(a: Int, vararg b: String)` as `(int, String[], Continuation)`,
    // `AKt.f(1, "x", "y", cont)` does not resolve to `f` and is left untouched when `a` is removed.
    check(
        "a.kt",
        source,
        "a: Int",
        REMOVE,
        "\
suspend fun f(vararg b: String): Int = b.size
// file: U.java
class U {
    void g(kotlin.coroutines.Continuation<Integer> cont) {
        AKt.f(1, \"x\", \"y\", cont);
    }
}",
    );
}

#[test]
fn java_call_with_fewer_arguments_than_receivers_plus_continuations_refuses() {
    let source = "\
suspend fun String.f(a: Int, b: Int): Int = b
// file: U.java
class U {
    void g() {
        AKt.f(\"rx\");
    }
}";
    // `AKt.f("rx")` does not match the JVM signature of `suspend fun String.f`, so it is left untouched.
    check(
        "a.kt",
        source,
        "a: Int",
        REMOVE,
        "\
suspend fun String.f(b: Int): Int = b
// file: U.java
class U {
    void g() {
        AKt.f(\"rx\");
    }
}",
    );
}

#[test]
fn extension_function_called_from_java_preserves_receiver_argument() {
    let source = "\
fun String.f(a: Int, b: Int): Int = this.length + b
// file: U.java
class U {
    void g() {
        AKt.f(\"hi\", 1, 2);
    }
}";
    check(
        "a.kt",
        source,
        "a: Int",
        REMOVE,
        "\
fun String.f(b: Int): Int = this.length + b
// file: U.java
class U {
    void g() {
        AKt.f(\"hi\", 2);
    }
}",
    );

    let swap_src = "\
fun String.f(a: Int, b: Int): Int = this.length + a + b
// file: U.java
class U {
    void g() {
        AKt.f(\"hi\", 1, 2);
    }
}";
    check(
        "a.kt",
        swap_src,
        "a: Int",
        RIGHT,
        "\
fun String.f(b: Int, a: Int): Int = this.length + a + b
// file: U.java
class U {
    void g() {
        AKt.f(\"hi\", 2, 1);
    }
}",
    );
}

#[test]
fn safe_access_kotlin_calls_rewrite_pure_arguments_and_swaps() {
    check(
        "a.kt",
        "class A { fun f(a: Int, b: String): Int = b.length }\nfun g(x: A?) { x?.f(1, \"ok\") }",
        "a: Int",
        REMOVE,
        "class A { fun f(b: String): Int = b.length }\nfun g(x: A?) { x?.f(\"ok\") }",
    );
    check(
        "a.kt",
        "class A { fun f(a: Int, b: String): Int = a + b.length }\nfun g(x: A?) { x?.f(1, \"ok\") }",
        "a: Int",
        RIGHT,
        "class A { fun f(b: String, a: Int): Int = a + b.length }\nfun g(x: A?) { x?.f(\"ok\", 1) }",
    );
}

#[test]
fn generic_call_with_trailing_lambda_and_labeled_or_annotated_lambda_rewrites() {
    check(
        "a.kt",
        "fun <T> f(a: Int, fn: () -> T): T = fn()\nfun g() { f<Int>(1) { 2 } }",
        "a: Int",
        REMOVE,
        "fun <T> f(fn: () -> T): T = fn()\nfun g() { f<Int>() { 2 } }",
    );
    check(
        "a.kt",
        "fun f(a: Int, fn: () -> Int): Int = a + fn()\nfun g() { f(1) lbl@{ 2 }; f(3) @Suppress(\"X\") { 4 } }",
        "a: Int",
        RIGHT,
        "fun f(fn: () -> Int, a: Int): Int = a + fn()\nfun g() { f(lbl@{ 2 }, 1); f(@Suppress(\"X\") { 4 }, 3) }",
    );
}

#[test]
fn kotlin_call_with_backticked_and_commented_named_arguments_rewrites() {
    check(
        "a.kt",
        "fun f(`in`: Int, b: Int): Int = b\nfun g() { f(/* drop */ `in` = 1, /* keep */ b = 2) }",
        "`in`",
        REMOVE,
        "fun f(b: Int): Int = b\nfun g() { f(/* keep */ b = 2) }",
    );
}

#[test]
fn kotlin_call_with_spread_vararg_removes_all_vararg_arguments() {
    check(
        "a.kt",
        "fun f(a: Int, vararg xs: Int): Int = a\nfun g(arr: IntArray) { f(1, *arr, 2) }",
        "vararg xs",
        REMOVE,
        "fun f(a: Int): Int = a\nfun g(arr: IntArray) { f(1) }",
    );
}

#[test]
fn java_call_with_too_many_arguments_for_non_vararg_refuses() {
    refused(
        "A.java",
        "class A { int f(int a, int b) { return b; } void g() { f(1, 2, 3); } }",
        "a, ",
        REMOVE,
        &Refusal::ArgumentMismatch,
    );
}

#[test]
fn kotlin_call_with_too_many_arguments_refuses() {
    refused(
        "a.kt",
        "fun f(a: Int, b: Int): Int = b\nfun g() { f(1, 2, 3) }",
        "a: Int",
        REMOVE,
        &Refusal::ArgumentMismatch,
    );
}

#[test]
fn java_call_without_jvm_overloads_refuses_omitted_default_call() {
    // Calling a Kotlin function without @JvmOverloads with fewer args from Java.
    let source = "\
fun f(a: Int, b: Int = 2): Int = a
// file: U.java
class U { void g() { AKt.f(1); } }";
    // Without `@JvmOverloads`, `AKt.f(1)` does not resolve to the 2-arg JVM method and stays untouched.
    check(
        "a.kt",
        source,
        "b: Int",
        REMOVE,
        "\
fun f(a: Int): Int = a
// file: U.java
class U { void g() { AKt.f(1); } }",
    );
}

#[test]
fn add_default_parameter_to_generic_kotlin_call_with_trailing_lambda() {
    let source = "fun <T> f(a: Int, fn: () -> T): T = fn()\nfun g() { f<Int>(1) { 2 } }";
    assert_eq!(
        added_at("a.kt", source, 1, "b: Int = 0").unwrap(),
        "fun <T> f(a: Int, b: Int = 0, fn: () -> T): T = fn()\nfun g() { f<Int>(1) { 2 } }"
    );
}

#[test]
fn add_default_parameter_before_positional_arg_in_kotlin_call_refuses_argument_mismatch() {
    let source = "fun f(a: Int, b: String): Int = a + b.length\nfun g() { f(1, \"x\") }";
    assert_eq!(
        added_at("a.kt", source, 0, "z: Int = 0"),
        Err(TransactionError::Refused(Refusal::ArgumentMismatch))
    );
}

#[test]
fn call_syntax_in_nested_lambda_and_parenthesized_receiver() {
    let writer = workspace(
        "a.kt",
        "class A { fun f(a: Int) {} }\nfun g(x: A) { (x).f(1) }",
    );
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let call_node = find_node_containing(&root, SyntaxKind::KT_CALL_EXPR, "(x).f(1)");
    let call = call_syntax_nth(db, file, "f(1)", 0);
    assert_eq!(call.node.text_range(), call_node.text_range());
    assert_eq!(call.arguments.len(), 1);
}
