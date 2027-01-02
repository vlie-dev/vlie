// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Tests for `selection.rs` occurrence grouping, `reads`, `writes_binding`,
//! `containing_blocks`, and `insertion_in_block` dominance rules.

use vlie_core::Language;
use vlie_ide_edit::code_action_api::CodeActionProvider;
use vlie_ide_extract::refactor::ExtractLocal;
use vlie_salsa::TestDb;

use crate::common::{
    apply_tx, compute_action, db_with_java_lang_stubs, extract_all_result, last_range, range,
};

#[test]
fn primitive_types_across_java_and_kotlin_are_eligible_for_replace_all() {
    for (language, source, expr) in [
        (
            Language::Java,
            "class A { double f(double d) { double a = d + 1.0; return d + 1.0; } }",
            "d + 1.0",
        ),
        (
            Language::Java,
            "class A { float f(float x) { float a = x + 1.0f; return x + 1.0f; } }",
            "x + 1.0f",
        ),
        (
            Language::Java,
            "class A { boolean f(boolean b) { boolean a = b == true; return b == true; } }",
            "b == true",
        ),
        (
            Language::Java,
            "class A { int f(char c) { int a = c + 1; return c + 1; } }",
            "c + 1",
        ),
        (
            Language::Kotlin,
            "fun f(d: Double): Double { val a = d + 1.0; return d + 1.0 }",
            "d + 1.0",
        ),
        (
            Language::Kotlin,
            "fun f(x: Float): Float { val a = x + 1.0f; return x + 1.0f }",
            "x + 1.0f",
        ),
        (
            Language::Kotlin,
            "fun f(b: Boolean): Boolean { val a = b == true; return b == true }",
            "b == true",
        ),
        (
            Language::Kotlin,
            "fun f(c: Char): Char { val a = c + 1; return c + 1 }",
            "c + 1",
        ),
    ] {
        let edited = extract_all_result(language, source, expr)
            .unwrap_or_else(|| panic!("expected replace-all for {language:?}:\n{source}"));
        assert_eq!(edited.matches(expr).count(), 1, "{edited}");
    }
}

#[test]
fn boxed_nullable_non_primitive_field_and_call_reads_are_not_shared() {
    for (language, source, expr) in [
        // Java boxed Integer is not a primitive type in `selection::primitive`.
        (
            Language::Java,
            "class A { int f(Integer n) { int a = n + 1; return n + 1; } }",
            "n + 1",
        ),
        // Java non-primitive String local read.
        (
            Language::Java,
            "class A { String f(String s) { String a = s + \"!\"; return s + \"!\"; } }",
            "s + \"!\"",
        ),
        // Java field read (DefKind::Field, not DefKind::Local).
        (
            Language::Java,
            "class A { int n; int f() { int a = n + 1; return n + 1; } }",
            "n + 1",
        ),
        // Java method call.
        (
            Language::Java,
            "class A { int g() { return 1; } int f() { int a = g() + 1; return g() + 1; } }",
            "g() + 1",
        ),
        // Kotlin nullable Int? local read.
        (
            Language::Kotlin,
            "fun f(n: Int?): Boolean { val a = n == null; return n == null }",
            "n == null",
        ),
        // Kotlin non-primitive class local read.
        (
            Language::Kotlin,
            "class S { operator fun plus(o: S): S = this }\nfun f(s: S): S { val a = s + s; return s + s }",
            "s + s",
        ),
        // Kotlin property/field read.
        (
            Language::Kotlin,
            "class A { val n: Int = 1; fun f(): Int { val a = n + 1; return n + 1 } }",
            "n + 1",
        ),
        // Kotlin function call.
        (
            Language::Kotlin,
            "fun g(): Int = 1\nfun f(): Int { val a = g() + 1; return g() + 1 }",
            "g() + 1",
        ),
    ] {
        let mut db = db_with_java_lang_stubs();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, expr));
        assert_eq!(
            actions.len(),
            1,
            "{language:?} should NOT share `{expr}`:\n{source}"
        );
    }
}

#[test]
fn prefix_compound_and_parenthesized_writes_act_as_barriers() {
    for (language, source) in [
        // Java prefix ++n and --n
        (
            Language::Java,
            "class A { int f(int n) { int x = n + 1; ++n; return n + 1; } }",
        ),
        (
            Language::Java,
            "class A { int f(int n) { int x = n + 1; --n; return n + 1; } }",
        ),
        // Java compound assignment n += 1
        (
            Language::Java,
            "class A { int f(int n) { int x = n + 1; n += 1; return n + 1; } }",
        ),
        // Java parenthesized assignment (n) = 2
        (
            Language::Java,
            "class A { int f(int n) { int x = n + 1; (n) = 2; return n + 1; } }",
        ),
        // Kotlin prefix ++n and --n
        (
            Language::Kotlin,
            "fun f(p: Int): Int { var n = p; val x = n + 1; ++n; return n + 1 }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int): Int { var n = p; val x = n + 1; --n; return n + 1 }",
        ),
        // Kotlin compound assignment n += 1
        (
            Language::Kotlin,
            "fun f(p: Int): Int { var n = p; val x = n + 1; n += 1; return n + 1 }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
        assert_eq!(
            actions.len(),
            1,
            "{language:?} write barrier should prevent replace-all:\n{source}"
        );
    }
}

#[test]
fn unrelated_variable_write_does_not_block_sharing_in_java_or_kotlin() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n, int m) { int x = n + 1; m++; m += 2; return n + 1; } }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int, q: Int): Int { var n = p; var m = q; val x = n + 1; m++; m += 2; return n + 1 }",
        ),
    ] {
        let edited = extract_all_result(language, source, "n + 1")
            .unwrap_or_else(|| panic!("unrelated write should not block sharing:\n{source}"));
        assert_eq!(edited.matches("n + 1").count(), 1, "{edited}");
    }
}

#[test]
fn call_between_occurrences_is_a_barrier_in_kotlin_but_not_for_java_locals() {
    // In Java, a method call cannot mutate a local variable `n`, so sharing is safe.
    let java_src =
        "class A { void side() {} int f(int n) { int x = n + 1; side(); return n + 1; } }";
    let edited = extract_all_result(Language::Java, java_src, "n + 1").unwrap();
    assert_eq!(edited.matches("n + 1").count(), 1, "{edited}");

    // In Kotlin, a call may invoke a lambda that mutates a captured `var n`, so it is a barrier.
    let kt_src =
        "fun side() {}\nfun f(p: Int): Int { var n = p; val x = n + 1; side(); return n + 1 }";
    let (db, file) = crate::common::single_kotlin(kt_src);
    let actions = ExtractLocal.offer_range(db.db(), file, range(kt_src, "n + 1"));
    assert_eq!(
        actions.len(),
        1,
        "Kotlin call must act as a barrier: {actions:?}"
    );
}

#[test]
fn bare_block_hoists_only_when_occurrence_is_in_its_first_statement() {
    // First statement of bare block is NOT the occurrence -> cannot hoist out of `{ ... }`.
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n) { { int y = 0; int x = n + 1; } return n + 1; } }",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int): Int { run { val y = 0; val x = n + 1 }; return n + 1 }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
        assert_eq!(
            actions.len(),
            1,
            "{language:?} must not hoist past preceding statement:\n{source}"
        );
    }

    // First statement of bare block IS the occurrence -> hoisting into enclosing block succeeds.
    let hoistable = "class A { int f(int n) { { int x = n + 1; } return n + 1; } }";
    let edited = extract_all_result(Language::Java, hoistable, "n + 1").unwrap();
    assert_eq!(edited.matches("n + 1").count(), 1, "{edited}");
}

#[test]
fn loops_try_catch_and_lambdas_stop_containing_blocks() {
    for (language, source) in [
        // Java while loop
        (
            Language::Java,
            "class A { int f(int n, boolean b) { int x = n + 1; while (b) { int y = n + 1; break; } return x; } }",
        ),
        // Java for loop
        (
            Language::Java,
            "class A { int f(int n) { int x = n + 1; for (int i = 0; i < 1; i++) { int y = n + 1; } return x; } }",
        ),
        // Java try-catch
        (
            Language::Java,
            "class A { int f(int n) { int x = n + 1; try { int y = n + 1; } catch (Exception e) {} return x; } }",
        ),
        // Java lambda body
        (
            Language::Java,
            "interface R { int get(); } class A { R f(int n) { int x = n + 1; return () -> { return n + 1; }; } }",
        ),
        // Kotlin while loop
        (
            Language::Kotlin,
            "fun f(n: Int, b: Boolean): Int { val x = n + 1; while (b) { val y = n + 1; break }; return x }",
        ),
        // Kotlin try-catch
        (
            Language::Kotlin,
            "fun f(n: Int): Int { val x = n + 1; try { val y = n + 1 } catch (e: Exception) {}; return x }",
        ),
        // Kotlin lambda body
        (
            Language::Kotlin,
            "fun take(g: () -> Int) {}\nfun f(n: Int): Int { val x = n + 1; take { val y = n + 1; y }; return x }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        // Selecting the inner occurrence inside the loop/try/lambda must not
        // climb out past the boundary to group with the outer occurrence.
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(source, "n + 1"));
        assert_eq!(
            actions.len(),
            1,
            "{language:?} inner occurrence must not cross boundary:\n{source}"
        );
    }
}

#[test]
fn selecting_occurrence_after_write_barrier_only_groups_post_barrier_occurrences() {
    let source = "class A { int f(int n) { int a = n + 1; n++; int b = n + 1; return n + 1; } }";
    let (db, file) = crate::common::single_java(source);

    // Selecting the first occurrence (before `n++`) cannot group with the ones after `n++`.
    let before_actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
    assert_eq!(before_actions.len(), 1, "{before_actions:?}");

    // Selecting the last occurrence (after `n++`) groups the two post-barrier occurrences only.
    let after_actions = ExtractLocal.offer_range(db.db(), file, last_range(source, "n + 1"));
    assert_eq!(after_actions.len(), 2, "{after_actions:?}");
    let all = after_actions
        .iter()
        .find(|(title, _)| title.contains("replace all"))
        .unwrap();
    let tx = compute_action(db.db(), file, &all.1).unwrap();
    let edited = apply_tx(source, &tx);
    // One original `n + 1` before `n++`, plus one extracted initializer after `n++`.
    assert_eq!(edited.matches("n + 1").count(), 2, "{edited}");
    assert!(
        edited.find("n++;").unwrap() < edited.find("final int value = n + 1;").unwrap(),
        "extracted declaration must be placed after the write barrier:\n{edited}"
    );
}

#[test]
fn selecting_middle_of_three_occurrences_hoists_to_first_and_replaces_all() {
    let source = "class A { int f(int n) { int a = n + 1; int b = n + 1; return n + 1; } }";
    let (db, file) = crate::common::single_java(source);
    let first_idx = source.find("n + 1").unwrap();
    let middle_idx = source[first_idx + 5..].find("n + 1").unwrap() + first_idx + 5;
    let middle_range =
        rowan::TextRange::at((middle_idx as u32).into(), rowan::TextSize::of("n + 1"));
    let actions = ExtractLocal.offer_range(db.db(), file, middle_range);
    assert_eq!(actions.len(), 2, "{actions:?}");
    let all = actions
        .iter()
        .find(|(title, _)| title.contains("replace all"))
        .unwrap();
    let tx = compute_action(db.db(), file, &all.1).unwrap();
    let edited = apply_tx(source, &tx);
    assert_eq!(edited.matches("n + 1").count(), 1, "{edited}");
    assert!(
        edited.find("final int value = n + 1;").unwrap() < edited.find("int a = value;").unwrap(),
        "declaration must precede first occurrence:\n{edited}"
    );
}

#[test]
fn outer_evaluation_dominates_doubly_nested_if_branches() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n, boolean a, boolean b) { int x = n + 1; if (a) { if (b) { return n + 1; } } return x; } }",
        ),
        (
            Language::Kotlin,
            "fun f(n: Int, a: Boolean, b: Boolean): Int { val x = n + 1; if (a) { if (b) { return n + 1 } }; return x }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(source, "n + 1"));
        assert_eq!(actions.len(), 2, "{language:?}: {actions:?}");
        let all = actions
            .iter()
            .find(|(title, _)| title.contains("replace all"))
            .unwrap();
        let tx = compute_action(db.db(), file, &all.1).unwrap();
        let edited = apply_tx(source, &tx);
        assert_eq!(edited.matches("n + 1").count(), 1, "{edited}");
    }
}

#[test]
fn write_inside_conditional_branch_blocks_sharing_across_it() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n, boolean b) { int x = n + 1; if (b) { n = 0; } return n + 1; } }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int, b: Boolean): Int { var n = p; val x = n + 1; if (b) { n = 0 }; return n + 1 }",
        ),
    ] {
        let mut db = TestDb::new();
        let file = db.add_file_lang(source, language).0;
        db.seal_workspace();
        let actions = ExtractLocal.offer_range(db.db(), file, range(source, "n + 1"));
        assert_eq!(
            actions.len(),
            1,
            "{language:?} branch write must block sharing:\n{source}"
        );
    }
}

#[test]
fn multi_variable_expression_checks_writes_to_each_read_binding() {
    // Writing `a` blocks sharing `a + b`.
    let write_a = "class A { int f(int a, int b) { int x = a + b; a = 9; return a + b; } }";
    let (db, file) = crate::common::single_java(write_a);
    assert_eq!(
        ExtractLocal
            .offer_range(db.db(), file, range(write_a, "a + b"))
            .len(),
        1
    );

    // Writing `b` blocks sharing `a + b`.
    let write_b = "class A { int f(int a, int b) { int x = a + b; b = 9; return a + b; } }";
    let (db, file) = crate::common::single_java(write_b);
    assert_eq!(
        ExtractLocal
            .offer_range(db.db(), file, range(write_b, "a + b"))
            .len(),
        1
    );

    // Writing unrelated `c` does NOT block sharing `a + b`.
    let write_c = "class A { int f(int a, int b, int c) { int x = a + b; c = 9; return a + b; } }";
    let edited = extract_all_result(Language::Java, write_c, "a + b").unwrap();
    assert_eq!(edited.matches("a + b").count(), 1, "{edited}");
}

#[test]
fn literal_only_occurrences_ignore_intervening_variable_writes() {
    for (language, source) in [
        (
            Language::Java,
            "class A { int f(int n) { int x = 12 + 30; n++; return 12 + 30; } }",
        ),
        (
            Language::Kotlin,
            "fun f(p: Int): Int { var n = p; val x = 12 + 30; n++; return 12 + 30 }",
        ),
    ] {
        let edited = extract_all_result(language, source, "12 + 30")
            .unwrap_or_else(|| panic!("literal expression should share past writes:\n{source}"));
        assert_eq!(edited.matches("12 + 30").count(), 1, "{edited}");
    }
}

#[test]
fn kotlin_do_while_and_for_loops_stop_containing_blocks() {
    for source in [
        "fun f(n: Int, b: Boolean): Int { val x = n + 1; do { val y = n + 1 } while (b); return x }",
        "fun f(n: Int, xs: IntArray): Int { val x = n + 1; for (i in xs) { val y = n + 1 }; return x }",
    ] {
        let (db, file) = crate::common::single_kotlin(source);
        let actions = ExtractLocal.offer_range(db.db(), file, last_range(source, "n + 1"));
        assert_eq!(
            actions.len(),
            1,
            "loop must stop containing_blocks:\n{source}"
        );
    }
}
