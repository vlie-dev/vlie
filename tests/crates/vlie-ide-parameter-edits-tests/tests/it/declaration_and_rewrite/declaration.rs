// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests for `change_signature::declaration` across Java and Kotlin.

use rowan::{TextRange, TextSize};
use vlie_formatter::FormatOptions;
use vlie_ide_edit::code_action_api::{CodeActionData, MoveDirection};
use vlie_ide_edit::transaction::TransactionError;
use vlie_ide_parameter_edits::change_signature::{Refusal, add_default_parameter};

use crate::support::{
    LEFT, REMOVE, RIGHT, actions, actions_at_range, added_at, check, compute_code_action, edited,
    symbol_id_at, titles, workspace,
};

// ---------------------------------------------------------------------------
// Java methods, parameter modifiers, types, and receiver parameters
// ---------------------------------------------------------------------------

#[test]
fn java_method_remove_first_middle_and_last_parameter() {
    for (source, at, expected) in [
        (
            "class A { int f(int a, int b, int c) { return b + c; } }",
            "a, ",
            "class A { int f(int b, int c) { return b + c; } }",
        ),
        (
            "class A { int f(int a, int b, int c) { return a + c; } }",
            "b, ",
            "class A { int f(int a, int c) { return a + c; } }",
        ),
        (
            "class A { int f(int a, int b, int c) { return a + b; } }",
            "c) {",
            "class A { int f(int a, int b) { return a + b; } }",
        ),
    ] {
        check("A.java", source, at, REMOVE, expected);
    }
}

#[test]
fn java_method_swap_parameters_left_and_right() {
    let source = "class A { void f(int a, String b, boolean c) {} }";
    check(
        "A.java",
        source,
        "a, ",
        RIGHT,
        "class A { void f(String b, int a, boolean c) {} }",
    );
    check(
        "A.java",
        source,
        "c) {",
        LEFT,
        "class A { void f(int a, boolean c, String b) {} }",
    );
}

#[test]
fn java_receiver_parameter_is_skipped_and_shifts_positions() {
    let source = "class A { void f(A this, int a, String b) {} }";
    assert_eq!(titles("A.java", source, "this, "), Vec::<String>::new());
    assert_eq!(
        titles("A.java", source, "a, "),
        ["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
    assert_eq!(
        titles("A.java", source, "b) {"),
        ["Remove unused parameter 'b'", "Move parameter 'b' left"]
    );
    check(
        "A.java",
        source,
        "a, ",
        REMOVE,
        "class A { void f(A this, String b) {} }",
    );
    check(
        "A.java",
        source,
        "a, ",
        RIGHT,
        "class A { void f(A this, String b, int a) {} }",
    );
}

#[test]
fn java_final_and_annotated_parameters_preserved_on_remove_and_swap() {
    let source =
        "class A { void f(@Deprecated final int a, @SuppressWarnings(\"all\") final String b) {} }";
    check(
        "A.java",
        source,
        "a, ",
        REMOVE,
        "class A { void f(@SuppressWarnings(\"all\") final String b) {} }",
    );
    check(
        "A.java",
        source,
        "a, ",
        RIGHT,
        "class A { void f(@SuppressWarnings(\"all\") final String b, @Deprecated final int a) {} }",
    );
}

#[test]
fn java_generic_array_and_c_style_array_parameters() {
    let generic =
        "import java.util.*; class A { void f(List<String> a, Map<String, Integer> b) {} }";
    check(
        "A.java",
        generic,
        "a, ",
        RIGHT,
        "import java.util.*; class A { void f(Map<String, Integer> b, List<String> a) {} }",
    );
    check(
        "A.java",
        generic,
        "a, ",
        REMOVE,
        "import java.util.*; class A { void f(Map<String, Integer> b) {} }",
    );
    check(
        "A.java",
        "class A { void f(int[] a, String[][] b) {} }",
        "a, ",
        RIGHT,
        "class A { void f(String[][] b, int[] a) {} }",
    );
    let c_style = "class A { void f(int a[], String b[]) {} }";
    check(
        "A.java",
        c_style,
        "a[], ",
        RIGHT,
        "class A { void f(String b[], int a[]) {} }",
    );
    check(
        "A.java",
        c_style,
        "a[], ",
        REMOVE,
        "class A { void f(String b[]) {} }",
    );
}

#[test]
fn java_varargs_positioning_offer_removal_and_direct_swap_refusal() {
    let source = "class A { void f(int a, int b, String... c) {} }";
    assert_eq!(
        titles("A.java", source, "a, "),
        ["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
    assert_eq!(
        titles("A.java", source, "b, "),
        ["Remove unused parameter 'b'", "Move parameter 'b' left"]
    );
    assert_eq!(
        titles("A.java", source, "c) {"),
        ["Remove unused parameter 'c'"]
    );
    check(
        "A.java",
        source,
        "c) {",
        REMOVE,
        "class A { void f(int a, int b) {} }",
    );

    // Direct compute with MoveDirection::Right into varargs or MoveDirection::Left on varargs refuses.
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let function = symbol_id_at(&writer, "f(");
    for (index, name, direction) in [
        (1, "b", MoveDirection::Right),
        (2, "c", MoveDirection::Left),
    ] {
        let data = CodeActionData::MoveParameter {
            function: function.clone(),
            index,
            name: name.into(),
            direction,
        };
        assert_eq!(
            compute_code_action(db, file, &data, &FormatOptions::default()),
            Err(TransactionError::Refused(Refusal::Vararg))
        );
    }
}

// ---------------------------------------------------------------------------
// Java constructors, interfaces, abstract methods, and override families
// ---------------------------------------------------------------------------

#[test]
fn java_constructors_offer_no_actions() {
    for source in [
        "class A { A(int a, int b) {} }",
        "enum E { ONE(1, 2); E(int a, int b) {} }",
        "record R(int x) { R(int a, int b) { this(a); } }",
    ] {
        assert_eq!(titles("A.java", source, "a, "), Vec::<String>::new());
    }
}

#[test]
fn java_interface_methods_sam_vs_multi_method_default_static_and_private() {
    // SAM interface offers nothing because lambdas can implement it.
    assert_eq!(
        titles("A.java", "interface I { void f(int a, int b); }", "a, "),
        Vec::<String>::new()
    );
    // Non-SAM interface abstract method has no body (no remove), but allows move.
    let non_sam = "interface I { void f(int a, int b); void g(); }";
    assert_eq!(
        titles("A.java", non_sam, "a, "),
        ["Move parameter 'a' right"]
    );
    check(
        "A.java",
        non_sam,
        "a, ",
        RIGHT,
        "interface I { void f(int b, int a); void g(); }",
    );
    // Default, static, and private interface methods offer both remove and move.
    for source in [
        "interface I { default void f(int a, int b) {} void g(); }",
        "interface I { static void f(int a, int b) {} void sam(); }",
        "interface I { private void f(int a, int b) {} void sam(); }",
    ] {
        assert_eq!(
            titles("A.java", source, "a, "),
            ["Remove unused parameter 'a'", "Move parameter 'a' right"],
            "{source}"
        );
    }
}

#[test]
fn java_abstract_method_allows_move_but_not_remove() {
    let source = "abstract class A { abstract void f(int a, int b); }";
    assert_eq!(
        titles("A.java", source, "a, "),
        ["Move parameter 'a' right"]
    );
    check(
        "A.java",
        source,
        "a, ",
        RIGHT,
        "abstract class A { abstract void f(int b, int a); }",
    );

    // Direct RemoveParameter compute on an abstract method refuses with NoBody.
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let remove = CodeActionData::RemoveParameter {
        function: symbol_id_at(&writer, "f("),
        index: 0,
        name: "a".into(),
    };
    assert_eq!(
        compute_code_action(db, file, &remove, &FormatOptions::default()),
        Err(TransactionError::Refused(Refusal::NoBody))
    );
}

#[test]
fn java_override_families_super_sub_and_sibling_classes() {
    // Super + two subclasses overriding the same method: all three are fixed.
    for source in [
        "class Base { void f(int a, int b) {} }\nclass Sub1 extends Base { void f(int a, int b) {} }\nclass Sub2 extends Base { void f(int a, int b) {} }",
        "class Sub1 extends Base { void f(int a, int b) {} }\nclass Sub2 extends Base { void f(int a, int b) {} }\nclass Base { void f(int a, int b) {} }",
    ] {
        assert_eq!(
            titles("A.java", source, "a, "),
            Vec::<String>::new(),
            "{source}"
        );
    }
    // Independent siblings, private subclass methods, and static subclass methods are free.
    for source in [
        "class Sub1 extends Base { void f(int a, int b) {} }\nclass Sub2 extends Base { void f(int a, int b) {} }\nclass Base {}",
        "class Sub extends Base { private void f(int a, int b) {} }\nclass Base { void f(int a, int b) {} }",
        "class Sub extends Base { static void f(int a, int b) {} }\nclass Base { static void f(int a, int b) {} }",
    ] {
        assert_eq!(
            titles("A.java", source, "a, "),
            ["Remove unused parameter 'a'", "Move parameter 'a' right"],
            "{source}"
        );
    }
}

#[test]
fn java_entry_points_and_non_entry_point_variants() {
    for source in [
        "class A { public static void main(String[] a) {} }",
        "class A { void main(int a, int b) {} }",
        "class A { private void readObject(java.io.ObjectInputStream a) {} }",
        "class A { private void writeObject(java.io.ObjectOutputStream a) {} }",
    ] {
        assert_eq!(
            titles("A.java", source, "a"),
            Vec::<String>::new(),
            "{source}"
        );
    }
    assert_eq!(
        titles(
            "A.java",
            "class A { public void readObject(int a) {} }",
            "a) {"
        ),
        ["Remove unused parameter 'a'"]
    );
    assert_eq!(
        titles(
            "A.java",
            "class A { private void writeObject(int a, int b) {} }",
            "a, "
        ),
        ["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
}

#[test]
fn java_syntax_error_type_param_and_record_helper() {
    // Syntax error inside f blocks f; syntax error in an unrelated method g does not.
    assert_eq!(
        titles("A.java", "class A { void f(int a, int b { } }", "a, "),
        Vec::<String>::new()
    );
    assert_eq!(
        titles(
            "A.java",
            "class A { void f(int a, int b) {} void g(int x { } }",
            "a, "
        ),
        ["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
    // Generic type parameter referenced in parameter type blocks remove, allows move.
    let generic = "class A { <T> void f(T a, int b) {} }";
    assert_eq!(
        titles("A.java", generic, "a, "),
        ["Move parameter 'a' right"]
    );
    check(
        "A.java",
        generic,
        "a, ",
        RIGHT,
        "class A { <T> void f(int b, T a) {} }",
    );
    // Record helper method that does not collide with a record component is editable.
    check(
        "A.java",
        "record R(int x) { void helper(int a, int b) {} }",
        "a, ",
        REMOVE,
        "record R(int x) { void helper(int b) {} }",
    );
}

// ---------------------------------------------------------------------------
// Kotlin functions, extensions, constructors, modifiers, and defaults
// ---------------------------------------------------------------------------

#[test]
fn kotlin_top_level_member_and_extension_functions() {
    check(
        "a.kt",
        "fun f(a: Int, b: String) {}",
        "a: Int",
        RIGHT,
        "fun f(b: String, a: Int) {}",
    );
    check(
        "a.kt",
        "class A { fun f(a: Int, b: String) {} }",
        "a: Int",
        REMOVE,
        "class A { fun f(b: String) {} }",
    );
    check(
        "a.kt",
        "fun String.f(a: Int, b: Long) = length + b",
        "a: Int",
        REMOVE,
        "fun String.f(b: Long) = length + b",
    );
    check(
        "a.kt",
        "fun String.f(a: Int, b: Long) = length",
        "a: Int",
        RIGHT,
        "fun String.f(b: Long, a: Int) = length",
    );
}

#[test]
fn kotlin_primary_val_var_and_secondary_constructors_offer_nothing() {
    for source in [
        "class A(a: Int, b: Int)",
        "class A(val a: Int, var b: String)",
        "class A private constructor(val a: Int, b: Int)",
        "class A { constructor(a: Int, b: Int) {} }",
    ] {
        assert_eq!(
            titles("a.kt", source, "a: Int"),
            Vec::<String>::new(),
            "{source}"
        );
    }
}

#[test]
fn kotlin_fixed_modifiers_expect_actual_and_private_with_unknown_super() {
    for source in [
        "expect fun f(a: Int, b: Int)",
        "actual fun f(a: Int, b: Int) {}",
        "expect class A { fun f(a: Int, b: Int) }",
        "actual class A { actual fun f(a: Int, b: Int) {} }",
        "external fun f(a: Int, b: Int)",
        "class A { operator fun invoke(a: Int, b: Int) {} }",
        "infix fun Int.f(a: Int) = this",
        "context(c: String) fun f(a: Int, b: Int) {}",
        "fun interface Sam { fun f(a: Int, b: Int) }",
        "class A : Missing() { fun f(a: Int, b: Int) {} }",
    ] {
        assert_eq!(
            titles("a.kt", source, "a: Int"),
            Vec::<String>::new(),
            "{source}"
        );
    }
    // Private member bypasses supertypes_resolved even with an unresolved supertype.
    assert_eq!(
        titles(
            "a.kt",
            "class A : Missing() { private fun f(a: Int, b: Int) {} }",
            "a: Int"
        ),
        ["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
}

#[test]
fn kotlin_vararg_in_middle_cannot_swap_with_either_neighbor() {
    let source = "fun f(a: Int, vararg b: String, c: Int) {}";
    assert_eq!(
        titles("a.kt", source, "a: Int"),
        ["Remove unused parameter 'a'"]
    );
    assert_eq!(
        titles("a.kt", source, "b: String"),
        ["Remove unused parameter 'b'"]
    );
    assert_eq!(
        titles("a.kt", source, "c: Int"),
        ["Remove unused parameter 'c'"]
    );
    check(
        "a.kt",
        source,
        "b: String",
        REMOVE,
        "fun f(a: Int, c: Int) {}",
    );
}

#[test]
fn kotlin_default_value_order_dependencies_and_argument_labels() {
    // Direct reference or `$a` template in right parameter's default blocks swap.
    for (source, right_at) in [
        ("fun f(a: Int = 1, b: Int = a) {}", "b: Int"),
        ("fun f(a: Int = 1, b: String = \"$a\") {}", "b: String"),
    ] {
        assert_eq!(
            titles("a.kt", source, "a: Int"),
            Vec::<String>::new(),
            "{source}"
        );
        assert_eq!(
            titles("a.kt", source, right_at),
            ["Remove unused parameter 'b'"],
            "{source}"
        );
    }
    // Argument label `a = 2` inside default does NOT reference parameter `a`.
    let label = "fun g(a: Int) = a\nfun f(a: Int = 1, b: Int = g(a = 2)) {}";
    assert_eq!(
        titles("a.kt", label, "a: Int = 1"),
        ["Remove unused parameter 'a'", "Move parameter 'a' right"]
    );
    check(
        "a.kt",
        label,
        "a: Int = 1",
        RIGHT,
        "fun g(a: Int) = a\nfun f(b: Int = g(a = 2), a: Int = 1) {}",
    );
    // Independent defaults swap freely.
    check(
        "a.kt",
        "fun f(a: Int = 1, b: Int = 2) {}",
        "a: Int",
        RIGHT,
        "fun f(b: Int = 2, a: Int = 1) {}",
    );
}

#[test]
fn kotlin_is_unused_ignores_argument_labels_and_handles_backticks_and_type_params() {
    // `a = b` inside body is a named argument label for `g`, not a read of `f`'s `a`.
    check(
        "a.kt",
        "fun g(a: Int) = a\nfun f(a: Int, b: Int) = g(a = b)",
        "a: Int, b",
        REMOVE,
        "fun g(a: Int) = a\nfun f(b: Int) = g(a = b)",
    );
    // Backtick-escaped parameter name: used vs unused.
    assert_eq!(
        titles("a.kt", "fun f(`val`: Int, b: Int) = `val`", "`val`"),
        ["Move parameter 'val' right"]
    );
    check(
        "a.kt",
        "fun f(`val`: Int, b: Int) = b",
        "`val`",
        REMOVE,
        "fun f(b: Int) = b",
    );
    // Type parameter referenced inside parameter type blocks removal (`TypeArgument`).
    assert_eq!(
        titles(
            "a.kt",
            "fun <T> f(a: List<T>, b: Int): List<T> = emptyList()",
            "a: List<T>"
        ),
        ["Move parameter 'a' right"]
    );
}

#[test]
fn kotlin_may_shadow_via_add_default_parameter() {
    for (source, index) in [
        ("val x = 1\nfun f(a: Int) = a + x", 1),
        ("val x = 1\nfun f(a: Int) = \"$x\"", 1),
        ("val x = 1\nfun f(a: Int = x) = a", 0),
    ] {
        assert_eq!(
            added_at("a.kt", source, index, "x: Int = 0"),
            Err(TransactionError::Refused(Refusal::Shadowing)),
            "{source}"
        );
    }
    // Qualified selector `obj.x` and named argument label `g(x = a)` do NOT shadow.
    assert_eq!(
        added_at(
            "a.kt",
            "class Box(val x: Int)\nfun f(obj: Box) = obj.x",
            1,
            "x: Int = 0"
        ),
        Ok("class Box(val x: Int)\nfun f(obj: Box, x: Int = 0) = obj.x".to_owned())
    );
    assert_eq!(
        added_at(
            "a.kt",
            "fun g(x: Int) = x\nfun f(a: Int) = g(x = a)",
            1,
            "x: Int = 0"
        ),
        Ok("fun g(x: Int) = x\nfun f(a: Int, x: Int = 0) = g(x = a)".to_owned())
    );
}

#[test]
fn add_default_parameter_rejects_java_bad_positions_duplicates_and_constructors() {
    assert_eq!(
        added_at("A.java", "class A { void f(int a) {} }", 1, "b: Int = 0"),
        Err(TransactionError::Refused(Refusal::NotKotlin))
    );
    assert_eq!(
        added_at("a.kt", "fun f(a: Int) {}", 2, "b: Int = 0"),
        Err(TransactionError::Refused(Refusal::ParameterPosition))
    );
    assert_eq!(
        added_at("a.kt", "fun f(a: Int) {}", 1, "a: Int = 0"),
        Err(TransactionError::Refused(Refusal::DuplicateParameter))
    );
    let writer = workspace("a.kt", "class A(val a: Int)");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let ctor = symbol_id_at(&writer, "A(");
    assert!(matches!(
        add_default_parameter(db, file, &ctor, 0, "b: Int = 0"),
        Err(TransactionError::StaleContent(_))
    ));
}

// ---------------------------------------------------------------------------
// Trailing commas, multiline parameter lists with comments, selection, .kts
// ---------------------------------------------------------------------------

#[test]
fn kotlin_trailing_comma_preserved_on_remove_and_swap() {
    let source = "fun f(\n    a: Int,\n    b: String,\n) {}";
    check(
        "a.kt",
        source,
        "b: String",
        REMOVE,
        "fun f(\n    a: Int,\n) {}",
    );
    check(
        "a.kt",
        source,
        "a: Int",
        RIGHT,
        "fun f(\n    b: String,\n    a: Int,\n) {}",
    );
}

#[test]
fn multiline_parameter_lists_with_line_and_block_comments() {
    let java_source = "\
class A {
    void f(
        /* first */ int a, // note a
        /* second */ String b // note b
    ) {}
}";
    check(
        "A.java",
        java_source,
        "a, ",
        RIGHT,
        "\
class A {
    void f(
        /* second */ String b, // note b
        /* first */ int a // note a
    ) {}
}",
    );
    check(
        "A.java",
        java_source,
        "a, ",
        REMOVE,
        "\
class A {
    void f(
        /* second */ String b // note b
    ) {}
}",
    );

    let kotlin_source = "\
fun f(
    // doc for a
    a: Int, // trailing a
    // doc for b
    b: String, // trailing b
) {}";
    check(
        "a.kt",
        kotlin_source,
        "a: Int",
        RIGHT,
        "\
fun f(
    // doc for b
    b: String, // trailing b
    // doc for a
    a: Int, // trailing a
) {}",
    );
    check(
        "a.kt",
        kotlin_source,
        "b: String",
        REMOVE,
        "\
fun f(
    // doc for a
    a: Int, // trailing a
) {}",
    );
}

#[test]
fn selection_range_inside_parameter_vs_spanning_two_parameters() {
    let source = "class A { void f(int alpha, int beta) {} }";
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);

    let alpha_start = source.find("alpha").unwrap();
    let inside = TextRange::new(
        TextSize::try_from(alpha_start).unwrap(),
        TextSize::try_from(alpha_start + "alpha".len()).unwrap(),
    );
    let inside_titles: Vec<String> = actions_at_range(db, file, inside)
        .into_iter()
        .map(|(t, _)| t)
        .collect();
    assert_eq!(
        inside_titles,
        [
            "Remove unused parameter 'alpha'",
            "Move parameter 'alpha' right"
        ]
    );

    // Range spanning across both `alpha` and `beta` offers nothing.
    let beta_end = source.find("beta").unwrap() + "beta".len();
    let spanning = TextRange::new(
        TextSize::try_from(alpha_start).unwrap(),
        TextSize::try_from(beta_end).unwrap(),
    );
    assert!(actions_at_range(db, file, spanning).is_empty());
    assert!(actions(&writer, "f(").is_empty());
}

#[test]
fn kotlin_script_file_supports_remove_and_swap() {
    let source = "class S { fun f(a: Int, b: String) = b }\nval r = S().f(1, \"ok\")";
    let writer = workspace("script.kts", source);
    let offered = actions(&writer, "a: Int");
    let (_, remove_data) = offered
        .iter()
        .find(|(t, _)| t.starts_with(REMOVE))
        .expect("remove action should be offered in .kts");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let tx = compute_code_action(db, file, remove_data, &FormatOptions::default())
        .expect("remove should succeed in .kts");
    assert_eq!(
        edited(&writer, &tx),
        "class S { fun f(b: String) = b }\nval r = S().f(\"ok\")"
    );
    check(
        "script.kts",
        "class S { fun f(a: Int, b: String) {} }\nval r = S().f(1, \"ok\")",
        "a: Int",
        RIGHT,
        "class S { fun f(b: String, a: Int) {} }\nval r = S().f(\"ok\", 1)",
    );
}
