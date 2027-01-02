// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `selection.rs`: cursor-mode expression expansion, out-of-bounds
//! ranges, `can_initialize` refusals, and `statement` movement rules.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_ide_edit::code_action_api::CodeActionProvider;
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::TestDb;

use crate::common::{apply_tx, compute_action, cursor_at, cursor_at_last, last_range, range};

#[test]
fn cursor_on_callee_expands_to_enclosing_call_expression() {
    // Java: cursor on `compute` inside `return compute(1);` expands to `compute(1)`.
    let java_src = "class A { int compute(int x) { return x; } int f() { return compute(1); } }";
    let (db, file) = crate::common::single_java(java_src);
    let actions = ExtractLocal.offer_range(db.db(), file, cursor_at_last(java_src, "compute"));
    assert_eq!(actions.len(), 1, "{actions:?}");
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(java_src, &tx);
    assert!(
        edited.contains("final int compute2 = compute(1);"),
        "{edited}"
    );
    assert!(edited.contains("return compute2;"), "{edited}");

    // Kotlin: cursor on `compute` inside `return compute(1)` expands to `compute(1)`.
    let kt_src = "fun compute(x: Int): Int = x\nfun f(): Int { return compute(1) }";
    let (db, file) = crate::common::single_kotlin(kt_src);
    let actions = ExtractLocal.offer_range(db.db(), file, cursor_at_last(kt_src, "compute"));
    assert_eq!(actions.len(), 1, "{actions:?}");
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(kt_src, &tx);
    assert!(edited.contains("val compute2 = compute(1)"), "{edited}");
    assert!(edited.contains("return compute2"), "{edited}");
}

#[test]
fn cursor_on_kotlin_selector_expands_through_dot_and_safe_access_chains() {
    for (source, marker, expected_decl, expected_ref) in [
        (
            "class A { fun getFoo(): Int = 1 }\nfun f(a: A): Int { return a.getFoo() }",
            "getFoo()",
            "val foo = a.getFoo()",
            "return foo",
        ),
        (
            "class A { fun getFoo(): Int = 1 }\nfun f(a: A?): Int? { return a?.getFoo() }",
            "getFoo()",
            "val foo = a?.getFoo()",
            "return foo",
        ),
        (
            "class B { fun getBar(): Int = 1 }\nclass A { val b: B = B() }\nfun f(a: A?): Int? { return a?.b?.getBar() }",
            "getBar()",
            "val bar = a?.b?.getBar()",
            "return bar",
        ),
        (
            "class B { val value: Int = 1 }\nclass A { val b: B = B() }\nfun f(a: A): Int { return a.b.value }",
            "value",
            "val int = a.b.value",
            "return int",
        ),
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, cursor_at_last(source, marker));
        assert_eq!(actions.len(), 1, "{source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(edited.contains(expected_decl), "{edited}");
        assert!(edited.contains(expected_ref), "{edited}");
    }
}

#[test]
fn out_of_bounds_selection_range_returns_no_offers() {
    let source = "class A { int f() { return 12 + 30; } }";
    let (db, file) = crate::common::single_java(source);
    let past_end = TextSize::from((source.len() + 10) as u32);
    assert!(
        ExtractLocal
            .offer_range(
                db.db(),
                file,
                TextRange::new(past_end, past_end + TextSize::from(2))
            )
            .is_empty()
    );
    assert!(
        ExtractLocal
            .offer_range(db.db(), file, TextRange::empty(past_end))
            .is_empty()
    );
}

#[test]
fn can_initialize_refuses_mutating_non_value_and_pattern_expressions() {
    for (language, source, expr) in [
        // Java ASSIGN_EXPR
        (
            Language::Java,
            "class A { int f(int n) { return (n = 2); } }",
            "n = 2",
        ),
        // Java POSTFIX_EXPR
        (
            Language::Java,
            "class A { int f(int n) { return n++; } }",
            "n++",
        ),
        // Java LAMBDA_EXPR (bare)
        (
            Language::Java,
            "interface R { int get(); } class A { R f() { return () -> 1; } }",
            "() -> 1",
        ),
        // Java METHOD_REF_EXPR
        (
            Language::Java,
            "interface R { int get(); } class A { int g() { return 1; } R f() { return this::g; } }",
            "this::g",
        ),
        // Java ARRAY_INIT_EXPR
        (
            Language::Java,
            "class A { void f() { int[] a = {1, 2}; } }",
            "{1, 2}",
        ),
        // Java SUPER_EXPR
        (
            Language::Java,
            "class Base { int g() { return 1; } } class A extends Base { int f() { return super.g(); } }",
            "super",
        ),
        // Java pattern variable inside `instanceof`
        (
            Language::Java,
            "class A { boolean f(Object x) { return x instanceof String s; } }",
            "x instanceof String s",
        ),
        // Java expression containing `++` or `--` in descendants
        (
            Language::Java,
            "class A { int f(int a, int n) { return a + n++; } }",
            "a + n++",
        ),
        (
            Language::Java,
            "class A { int f(int a, int n) { return a + --n; } }",
            "a + --n",
        ),
        // Kotlin KT_POSTFIX_EXPR
        (
            Language::Kotlin,
            "fun f(p: Int): Int { var n = p; return n++ }",
            "n++",
        ),
        // Kotlin KT_LAMBDA_EXPR (bare)
        (
            Language::Kotlin,
            "fun f(): (Int) -> Int { return { it + 1 } }",
            "{ it + 1 }",
        ),
        // Kotlin KT_CALLABLE_REF (bare)
        (
            Language::Kotlin,
            "fun inc(x: Int): Int = x + 1\nfun f(): (Int) -> Int { return ::inc }",
            "::inc",
        ),
        // Kotlin KT_JUMP_EXPR (`return`, `throw`)
        (
            Language::Kotlin,
            "fun f(): Int { return throw RuntimeException() }",
            "throw RuntimeException()",
        ),
        // Kotlin KT_SUPER_EXPR
        (
            Language::Kotlin,
            "open class Base { open fun g(): Int = 1 }\nclass A : Base() { fun f(): Int { return super.g() } }",
            "super",
        ),
        // Kotlin KT_SPREAD_EXPR
        (
            Language::Kotlin,
            "fun take(vararg xs: Int) {}\nfun f(arr: IntArray) { take(*arr) }",
            "*arr",
        ),
        // Kotlin KT_COLLECTION_LITERAL_EXPR
        (
            Language::Kotlin,
            "annotation class Ann(val xs: IntArray)\n@Ann([1, 2]) class A",
            "[1, 2]",
        ),
        // Kotlin expression containing `++` in descendants
        (
            Language::Kotlin,
            "fun f(a: Int, p: Int): Int { var n = p; return a + n++ }",
            "a + n++",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        assert!(
            ExtractLocal
                .offer_range(db.db(), file, last_range(source, expr))
                .is_empty(),
            "{language:?} should refuse `{expr}` in:\n{source}"
        );
    }
}

#[test]
fn local_var_decl_allows_first_declarator_and_refuses_second_declarator() {
    let first = "class A { void f() { int a = 12 + 30, b = 1; } }";
    let (db, file) = crate::common::single_java(first);
    let actions = ExtractLocal.offer_range(db.db(), file, range(first, "12 + 30"));
    assert_eq!(actions.len(), 1, "first declarator should be movable");
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(first, &tx);
    assert!(edited.contains("final int value = 12 + 30;"), "{edited}");

    let second = "class A { void f() { int a = 1, b = 12 + 30; } }";
    let (db, file) = crate::common::single_java(second);
    assert!(
        ExtractLocal
            .offer_range(db.db(), file, range(second, "12 + 30"))
            .is_empty(),
        "second declarator must not move before first declarator"
    );
}

#[test]
fn assignment_movement_refuses_compound_field_and_array_targets_but_allows_simple_local() {
    // Simple local assignment `n = 12 + 30` is allowed.
    for (language, source) in [
        (Language::Java, "class A { void f(int n) { n = 12 + 30; } }"),
        (Language::Kotlin, "fun f(p: Int) { var n = p; n = 12 + 30 }"),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
        assert_eq!(actions.len(), 1, "{language:?}: {source}");
    }

    // Compound assignment, field assignment, and array element assignment are refused.
    for (language, source) in [
        (
            Language::Java,
            "class A { void f(int n) { n += 12 + 30; } }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int) { var n = p; n += 12 + 30 }",
        ),
        (
            Language::Java,
            "class B { int b; } class A { void f(B a) { a.b = 12 + 30; } }",
        ),
        (
            Language::Kotlin,
            "class B(var b: Int)\nfun f(a: B) { a.b = 12 + 30 }",
        ),
        (
            Language::Java,
            "class A { void f(int[] arr) { arr[0] = 12 + 30; } }",
        ),
        (
            Language::Kotlin,
            "fun f(arr: IntArray) { arr[0] = 12 + 30 }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        assert!(
            ExtractLocal
                .offer_range(db.db(), file, range(source, "12 + 30"))
                .is_empty(),
            "{language:?} should refuse:\n{source}"
        );
    }
}

#[test]
fn short_circuit_and_elvis_refuse_rhs_but_allow_lhs() {
    // RHS of `||` and `?:` is refused.
    for (language, source, expr) in [
        (
            Language::Java,
            "class A { boolean f(boolean a) { return a || 12 > 30; } }",
            "12 > 30",
        ),
        (
            Language::Kotlin,
            "fun f(a: Boolean): Boolean { return a || 12 > 30 }",
            "12 > 30",
        ),
        (
            Language::Kotlin,
            "fun f(a: Int?): Int { return a ?: (12 + 30) }",
            "(12 + 30)",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        assert!(
            ExtractLocal
                .offer_range(db.db(), file, range(source, expr))
                .is_empty(),
            "{language:?} should refuse RHS:\n{source}"
        );
    }

    // LHS of `||`, `&&`, and `?:` is allowed.
    for (language, source, expr) in [
        (
            Language::Java,
            "class A { boolean f(boolean b) { return (12 > 30) || b; } }",
            "(12 > 30)",
        ),
        (
            Language::Kotlin,
            "fun f(b: Boolean): Boolean { return (12 > 30) || b }",
            "(12 > 30)",
        ),
        (
            Language::Kotlin,
            "fun make(): Int? = null\nfun f(): Int { return make() ?: 0 }",
            "make()",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(source, expr));
        assert_eq!(actions.len(), 1, "{language:?} should allow LHS:\n{source}");
    }
}

#[test]
fn binary_rhs_requires_literal_lhs_and_arg_list_requires_literal_prior_args() {
    // Binary RHS with non-literal LHS is refused; literal LHS is allowed.
    for (language, source, allowed) in [
        (
            Language::Java,
            "class A { int f(int x) { return x + (12 + 30); } }",
            false,
        ),
        (
            Language::Java,
            "class A { int f() { return 1 + (12 + 30); } }",
            true,
        ),
        (
            Language::Kotlin,
            "fun f(x: Int): Int { return x + (12 + 30) }",
            false,
        ),
        (
            Language::Kotlin,
            "fun f(): Int { return 1 + (12 + 30) }",
            true,
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
        assert_eq!(
            !actions.is_empty(),
            allowed,
            "{language:?} allowed={allowed}:\n{source}"
        );
    }

    // Argument after a non-literal prior argument is refused; after a literal arg is allowed.
    for (language, source, allowed) in [
        (
            Language::Java,
            "class A { int x() { return 1; } int g(int a, int b) { return a + b; } int f() { return g(x(), 12 + 30); } }",
            false,
        ),
        (
            Language::Java,
            "class A { int g(int a, int b) { return a + b; } int f() { return g(1, 12 + 30); } }",
            true,
        ),
        (
            Language::Kotlin,
            "fun x(): Int = 1\nfun g(a: Int, b: Int): Int = a + b\nfun f(): Int { return g(x(), 12 + 30) }",
            false,
        ),
        (
            Language::Kotlin,
            "fun g(a: Int, b: Int): Int = a + b\nfun f(): Int { return g(1, 12 + 30) }",
            true,
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
        assert_eq!(
            !actions.is_empty(),
            allowed,
            "{language:?} allowed={allowed}:\n{source}"
        );
    }
}

#[test]
fn call_callee_this_super_and_standalone_expression_statements_are_refused() {
    for (language, source, expr) in [
        // Chained call receiver (`f()` inside `f().g()`)
        (
            Language::Java,
            "class A { A f() { return this; } int g() { return 1; } int h() { return f().g(); } }",
            "f()",
        ),
        // `super(...)` constructor invocation argument
        (
            Language::Java,
            "class Base { Base(int n) {} } class A extends Base { A() { super(12 + 30); } }",
            "12 + 30",
        ),
        // `this.f(...)` qualified call argument
        (
            Language::Java,
            "class A { int f(int n) { return n; } int g() { return this.f(12 + 30); } }",
            "12 + 30",
        ),
        // Standalone Java EXPR_STMT (`foo();`)
        (
            Language::Java,
            "class A { int foo() { return 1; } void f() { foo(); } }",
            "foo()",
        ),
        // Standalone Kotlin KT_CALL_EXPR statement (`foo()`)
        (
            Language::Kotlin,
            "fun foo(): Int = 1\nfun f() { foo() }",
            "foo()",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        assert!(
            ExtractLocal
                .offer_range(db.db(), file, last_range(source, expr))
                .is_empty(),
            "{language:?} should refuse `{expr}` in:\n{source}"
        );
    }

    // Cursor on standalone `foo()` in Java is also refused.
    let java_stmt = "class A { int foo() { return 1; } void f() { foo(); } }";
    let (db, file) = crate::common::single_java(java_stmt);
    assert!(
        ExtractLocal
            .offer_range(db.db(), file, cursor_at(java_stmt, "foo();"))
            .is_empty()
    );
}

#[test]
fn cursor_on_binary_operator_or_literal_selects_complete_expression() {
    // Cursor on `+` in `12 + 30` selects `12 + 30`.
    for (language, source, expected_decl) in [
        (
            Language::Java,
            "class A { int f() { return 12 + 30; } }",
            "final int value = 12 + 30;",
        ),
        (
            Language::Kotlin,
            "fun f(): Int { return 12 + 30 }",
            "val int = 12 + 30",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, cursor_at(source, "+"));
        assert_eq!(actions.len(), 1, "{language:?}: {source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(edited.contains(expected_decl), "{edited}");
    }

    // Cursor inside literal `12` selects `12`.
    let java_lit = "class A { int f() { return 12 + 30; } }";
    let (db, file) = crate::common::single_java(java_lit);
    let actions = ExtractLocal.offer_range(db.db(), file, cursor_at(java_lit, "12"));
    assert_eq!(actions.len(), 1);
    let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
    let edited = apply_tx(java_lit, &tx);
    assert!(edited.contains("final int value = 12;"), "{edited}");
    assert!(edited.contains("return value + 30;"), "{edited}");
}

#[test]
fn selection_with_surrounding_whitespace_trims_to_significant_expression() {
    for (language, source, padded) in [
        (
            Language::Java,
            "class A { int f() { return   12 + 30  ; } }",
            "  12 + 30  ",
        ),
        (
            Language::Kotlin,
            "fun f(): Int { return   12 + 30   }",
            "  12 + 30  ",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, padded));
        assert_eq!(actions.len(), 1, "{language:?}: {source}");
        let tx = compute_action(db.db(), file, &actions[0].1).unwrap();
        let edited = apply_tx(source, &tx);
        assert!(edited.contains("= 12 + 30"), "{edited}");
    }
}

#[test]
fn condition_of_if_and_ternary_is_movable_while_branches_are_refused() {
    // Condition of `if` and ternary IS movable.
    for (language, source, cond) in [
        (
            Language::Java,
            "class A { int f() { if (12 + 30 > 0) { return 1; } return 0; } }",
            "12 + 30",
        ),
        (
            Language::Java,
            "class A { int f() { return (12 + 30 > 0) ? 1 : 2; } }",
            "12 + 30",
        ),
        (
            Language::Kotlin,
            "fun f(): Int { if (12 + 30 > 0) { return 1 }; return 0 }",
            "12 + 30",
        ),
        (
            Language::Kotlin,
            "fun f(): Int { return if (12 + 30 > 0) 1 else 2 }",
            "12 + 30",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, cond));
        assert_eq!(
            actions.len(),
            1,
            "{language:?} condition should be movable:\n{source}"
        );
    }
}

#[test]
fn parenthesized_literal_lhs_and_multiple_literal_prior_args_allow_movement() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f() { return (1) + (12 + 30); } }",
        ),
        (Language::Kotlin, "fun f(): Int { return (1) + (12 + 30) }"),
        (
            Language::Java,
            "class A { int g(int a, int b, int c) { return a + b + c; } int f() { return g(1, (2), 12 + 30); } }",
        ),
        (
            Language::Kotlin,
            "fun g(a: Int, b: Int, c: Int): Int = a + b + c\nfun f(): Int { return g(1, (2), 12 + 30) }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "12 + 30"));
        assert_eq!(
            actions.len(),
            1,
            "{language:?} should allow movement:\n{source}"
        );
    }
}
