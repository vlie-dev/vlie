// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `default_reader.rs`: reading and validating all
//! Java expression forms, literal ranges, operators, casts, `instanceof`,
//! constructors, arrays, field accesses, calls, method references, lambdas,
//! block straightness, and unsupported constructs.

use super::{added_param, apply_options, assert_changes, assert_options_refuses, assert_refuses};

const READER_HOST: &str = "\
package p;
import java.io.*;
import java.util.*;
import java.util.function.*;
public class RHost {
    public static int counter = 0;
    public static int[] arr = {10, 20};
    public static Object any = \"hello\";
    public static String text = \"abc\";
    public static Holder holder = new Holder();
    public int instField = 5;
    public int instMethod() { return 5; }
    public enum Kind { ALPHA, BETA }
    public record Pair(String first, int second) {}
    public static class Plain {}
    public static class Holder {
        public int value = 9;
        public int get() { return value; }
    }
    public static class Overloaded {
        public Overloaded(String s) {}
        public Overloaded(Integer i) {}
    }
    public class NonStaticInner {
        public NonStaticInner() {}
    }
    public static class GenericBox<T> {
        public GenericBox(T v) {}
    }
    public static int pick(String s) { return 1; }
    public static int pick(Integer i) { return 2; }
    public static <T> T echo(T v) { return v; }
    public static int sum(int... xs) { return xs.length; }
    public void f() {}
    void call() { f(); }
}";

#[test]
fn integer_literal_range_boundaries_and_out_of_range_refusals() {
    // Valid boundary literals.
    for (param, expected) in [
        ("int x = 2147483647", "f(2147483647);"),
        ("int x = -2147483648", "f(-2147483648);"),
        ("int x = 0x80000000", "f(0x80000000);"),
        ("int x = 0xFFFFFFFF", "f(0xFFFFFFFF);"),
        ("long x = 9223372036854775807L", "f(9223372036854775807L);"),
        (
            "long x = -9223372036854775808L",
            "f(-9223372036854775808L);",
        ),
        ("long x = 0x8000000000000000L", "f(0x8000000000000000L);"),
        ("long x = 0xFFFFFFFFFFFFFFFFL", "f(0xFFFFFFFFFFFFFFFFL);"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    // Out-of-range positive literals without unary minus are refused.
    for param in [
        "int x = 2147483648",
        "int x = 9999999999",
        "long x = 9223372036854775808L",
        "long x = 99999999999999999999L",
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            "out of range",
        );
    }
}

#[test]
fn unary_postfix_and_assignment_on_static_field_vs_own_variable() {
    // Prefix/postfix and assignment on a static field are allowed in Java.
    for (param, expected) in [
        ("int x = +counter", "f(+RHost.counter);"),
        ("int x = -counter", "f(-RHost.counter);"),
        ("int x = ~counter", "f(~RHost.counter);"),
        ("boolean x = !false", "f(!false);"),
        ("int x = ++counter", "f(++RHost.counter);"),
        ("int x = counter++", "f(RHost.counter++);"),
        ("int x = --counter", "f(--RHost.counter);"),
        ("int x = counter--", "f(RHost.counter--);"),
        ("int x = counter = 5", "f(RHost.counter = 5);"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    // Mutating a lambda parameter or local variable inside the default is refused.
    for param in [
        "IntUnaryOperator op = x -> ++x",
        "IntUnaryOperator op = x -> x++",
        "IntUnaryOperator op = x -> x = 1",
        "IntSupplier s = () -> { int a = 1; a = 2; return a; }",
        "IntSupplier s = () -> { int a = 1; a++; return a; }",
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            "can't be checked",
        );
    }
}

#[test]
fn binary_operators_precedence_and_parentheses() {
    for (param, expected) in [
        ("int x = 1 + 2 * 3 - 4 / 2 % 2", "f(1 + 2 * 3 - 4 / 2 % 2);"),
        ("int x = (1 + 2) * (3 - 4)", "f((1 + 2) * (3 - 4));"),
        ("int x = (1 << 3) | (4 >> 1)", "f((1 << 3) | (4 >> 1));"),
        ("int x = (0xFF & 0x0F) ^ 1", "f((0xFF & 0x0F) ^ 1);"),
        ("int x = -1 >>> 24", "f(-1 >>> 24);"),
        (
            "boolean x = 1 < 2 && 3 >= 3 || false",
            "f(1 < 2 && 3 >= 3 || false);",
        ),
        ("boolean x = 1 == 1 && 2 != 3", "f(1 == 1 && 2 != 3);"),
        ("String x = \"a\" + 1 + true", "f(\"a\" + 1 + true);"),
        ("String x = 1 + \"a\"", "f(1 + \"a\");"),
        ("double x = 1 + 2.5", "f(1 + 2.5);"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    // Invalid operator/operand combinations fail to compile.
    for param in [
        "int x = -\"s\"",
        "boolean x = !0",
        "int x = ~1.5",
        "int x = 1 << 1.5",
        "boolean x = \"a\" == 1",
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            "doesn't compile",
        );
    }
}

#[test]
fn ternary_and_cast_expressions_validate_types() {
    for (param, expected) in [
        ("int x = true ? 1 : 2", "f(true ? 1 : 2);"),
        (
            "int x = counter > 0 ? (counter > 5 ? 2 : 1) : 0",
            "f(RHost.counter > 0 ? (RHost.counter > 5 ? 2 : 1) : 0);",
        ),
        (
            "String x = true ? text : null",
            "f(true ? RHost.text : null);",
        ),
        ("byte x = (byte) (1 + 2)", "f((byte) (1 + 2));"),
        ("String x = (String) any", "f((String) RHost.any);"),
        ("List<?> x = (List<?>) any", "f((List<?>) RHost.any);"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "int x = 1 ? 2 : 3")],
        "doesn't compile",
    );
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "Integer x = (Integer) \"abc\"")],
        "doesn't compile",
    );
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "byte x = true ? 1 : 2")],
        "so cast it",
    );
}

#[test]
fn instanceof_valid_forms_and_invalid_type_test_refusals() {
    for (param, expected) in [
        (
            "boolean x = any instanceof String",
            "f(RHost.any instanceof String);",
        ),
        (
            "boolean x = any instanceof int[]",
            "f(RHost.any instanceof int[]);",
        ),
        (
            "boolean x = any instanceof Pair",
            "f(RHost.any instanceof Pair);",
        ),
        (
            "boolean x = any instanceof String s && s.length() > 0",
            "f(RHost.any instanceof String s && s.length() > 0);",
        ),
        (
            "boolean x = text instanceof String s",
            "f(RHost.text instanceof String s);",
        ),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    // Primitive operand or primitive target type is refused.
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "boolean x = counter instanceof Object")],
        "can't be checked",
    );
    // Uncastable reference type is refused.
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "boolean x = text instanceof Integer")],
        "the value can't have that type",
    );
    // Record deconstruction pattern is refused.
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[(
            "parameters",
            "boolean x = any instanceof Pair(String a, int b)",
        )],
        "can't be checked",
    );
}

#[test]
fn object_creation_covers_generics_nested_inner_anonymous_and_errors() {
    for (param, expected) in [
        ("Plain x = new Plain()", "f(new Plain());"),
        ("Pair x = new Pair(\"a\", 1)", "f(new Pair(\"a\", 1));"),
        (
            "Overloaded x = new Overloaded(\"a\")",
            "f(new Overloaded(\"a\"));",
        ),
        ("Overloaded x = new Overloaded(1)", "f(new Overloaded(1));"),
        (
            "GenericBox<String> x = new GenericBox<>(\"a\")",
            "f(new GenericBox<>(\"a\"));",
        ),
        (
            "GenericBox<List<Integer>> x = new GenericBox<List<Integer>>(List.of(1))",
            "f(new GenericBox<List<Integer>>(List.of(1)));",
        ),
        (
            "Map<String, List<Integer>> x = new HashMap<>()",
            "f(new HashMap<>());",
        ),
        ("List x = new ArrayList()", "f(new ArrayList());"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    // Non-static inner class cannot be instantiated without an enclosing instance.
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "NonStaticInner x = new NonStaticInner()")],
        "can't create an instance of the class",
    );
    // Anonymous class body is refused.
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "Object x = new Object() {}")],
        "can't be checked",
    );
    // Unresolved class type is refused.
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "Object x = new NoSuchClass()")],
        "Cannot resolve type",
    );
    // Ambiguous / wrong-arity constructor calls fail to compile.
    for param in [
        "Overloaded x = new Overloaded(null)",
        "Plain x = new Plain(1)",
        "Pair x = new Pair(1)",
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            "doesn't compile",
        );
    }
}

#[test]
fn array_creation_initializers_and_element_access() {
    for (param, expected) in [
        ("int[] a = new int[0]", "f(new int[0]);"),
        ("int[] a = new int[3]", "f(new int[3]);"),
        ("int[] a = new int[] {1, 2, 3}", "f(new int[] {1, 2, 3});"),
        ("int[][] a = new int[2][]", "f(new int[2][]);"),
        (
            "String[] a = new String[] {text, \"z\"}",
            "f(new String[] {RHost.text, \"z\"});",
        ),
        ("int x = arr[0]", "f(RHost.arr[0]);"),
        ("int x = arr.length", "f(RHost.arr.length);"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    for param in [
        "int[] a = new int[\"bad\"]",
        "int[] a = new int[] {1, \"bad\"}",
        "int x = arr[\"idx\"]",
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            "doesn't compile",
        );
    }
}

#[test]
fn field_access_names_enums_and_instance_value_chains() {
    for (param, expected) in [
        ("int x = counter", "f(RHost.counter);"),
        ("int x = RHost.counter", "f(RHost.counter);"),
        ("int x = p.RHost.counter", "f(RHost.counter);"),
        ("Kind k = Kind.ALPHA", "f(Kind.ALPHA);"),
        ("Kind k = RHost.Kind.BETA", "f(Kind.BETA);"),
        ("int x = holder.value", "f(RHost.holder.value);"),
        ("int x = RHost.holder.value", "f(RHost.holder.value);"),
        ("int x = new Holder().value", "f(new Holder().value);"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    // Bare class name as a value, unknown name, or instance field on class are refused.
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "Object x = RHost")],
        "doesn't compile",
    );
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "Object x = p.RHost")],
        "can't be checked",
    );
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "int x = UNKNOWN")],
        "is no static field of `RHost`",
    );
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "int x = RHost.instField")],
        "has no static field `instField`",
    );
}

#[test]
fn static_instance_generic_and_vararg_calls_in_defaults() {
    for (param, expected) in [
        ("int x = pick(\"a\")", "f(RHost.pick(\"a\"));"),
        ("int x = pick(1)", "f(RHost.pick(1));"),
        (
            "int x = pick((String) null)",
            "f(RHost.pick((String) null));",
        ),
        ("String x = echo(\"hi\")", "f(RHost.echo(\"hi\"));"),
        (
            "String x = RHost.<String>echo(\"hi\")",
            "f(RHost.<String>echo(\"hi\"));",
        ),
        ("int x = sum()", "f(RHost.sum());"),
        ("int x = sum(1, 2, 3)", "f(RHost.sum(1, 2, 3));"),
        ("int x = holder.get()", "f(RHost.holder.get());"),
        ("int x = text.length()", "f(RHost.text.length());"),
        ("String x = \"ab\".trim()", "f(\"ab\".trim());"),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "int x = pick(null)")],
        "doesn't compile",
    );
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "int x = instMethod()")],
        "has no static method `instMethod`",
    );
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[("parameters", "int x = RHost.instMethod()")],
        "has no static method `instMethod`",
    );
}

#[test]
fn method_references_cover_static_bound_unbound_constructor_and_array() {
    for (param, expected) in [
        (
            "Function<String, Integer> fn = RHost::pick",
            "f(RHost::pick);",
        ),
        (
            "Function<String, Integer> fn = Integer::parseInt",
            "f(Integer::parseInt);",
        ),
        ("IntSupplier fn = holder::get", "f(RHost.holder::get);"),
        ("IntSupplier fn = text::length", "f(RHost.text::length);"),
        (
            "Function<String, Integer> fn = String::length",
            "f(String::length);",
        ),
        ("Supplier<Plain> fn = Plain::new", "f(Plain::new);"),
        (
            "Function<String, Overloaded> fn = Overloaded::new",
            "f(Overloaded::new);",
        ),
        (
            "BiFunction<String, Integer, Pair> fn = Pair::new",
            "f(Pair::new);",
        ),
        ("IntFunction<int[]> fn = int[]::new", "f(int[]::new);"),
        (
            "IntFunction<String[]> fn = String[]::new",
            "f(String[]::new);",
        ),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    for (param, reason) in [
        (
            "Supplier<String> fn = Object::noSuchMethod",
            "doesn't compile",
        ),
        (
            "Supplier<Overloaded> fn = Overloaded::new",
            "can't be checked",
        ),
        (
            "Function<Integer, Plain> fn = Plain::new",
            "doesn't compile",
        ),
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            reason,
        );
    }
}

#[test]
fn lambdas_straight_blocks_duplicate_names_and_control_flow_refusals() {
    // Valid expression and straight-block lambdas.
    for (param, expected) in [
        ("Runnable r = () -> {}", "f(() -> {});"),
        (
            "Runnable r = () -> { sum(1); }",
            "f(() -> { RHost.sum(1); });",
        ),
        ("IntUnaryOperator op = x -> x + 1", "f(x -> x + 1);"),
        (
            "IntBinaryOperator op = (int a, int b) -> a + b",
            "f((int a, int b) -> a + b);",
        ),
        (
            "BinaryOperator<String> op = (var a, var b) -> a + b",
            "f((var a, var b) -> a + b);",
        ),
        (
            "Function<String, String> fn = s -> { String t = s.trim(); return t; }",
            "f(s -> { String t = s.trim(); return t; });",
        ),
        (
            "Function<String, String> fn = _ -> \"fixed\"",
            "f(_ -> \"fixed\");",
        ),
    ] {
        assert_changes(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }

    // Non-straight blocks (control flow, uninitialized local, try-catch).
    for param in [
        "IntUnaryOperator op = x -> { if (x > 0) return x; return 0; }",
        "Runnable r = () -> { for (int i = 0; i < 2; i++) {} }",
        "Runnable r = () -> { while (false) {} }",
        "Runnable r = () -> { try { sum(1); } finally {} }",
        "Supplier<Integer> s = () -> { int a; return 1; }",
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            "can't be checked",
        );
    }

    // Duplicate declared variable names in overlapping scopes.
    for param in [
        "Comparator<String> c = (a, a) -> 0",
        "Function<String, String> fn = a -> { String a = \"x\"; return a; }",
    ] {
        assert_refuses(
            "p/RHost.java",
            READER_HOST,
            "f()",
            &[("parameters", param)],
            "can't be checked",
        );
    }
}

#[test]
fn unsupported_switch_expression_and_comment_trivia_preservation() {
    assert_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &[(
            "parameters",
            "int x = switch (counter) { case 0 -> 1; default -> 2; }",
        )],
        "can't be checked",
    );

    // Leading trivia/comments inside the default expression are preserved.
    let opts = added_param("int", "x", "/* base */ counter + 1");
    let rendered = apply_options("p/RHost.java", READER_HOST, "f()", &opts)
        .expect("default with inline comment");
    assert!(
        rendered.contains("f(/* base */ RHost.counter + 1);"),
        "{rendered}"
    );

    // Unclosed comment fails syntax parsing.
    let bad_comment = added_param("int", "x", "/* unclosed 1");
    assert_options_refuses(
        "p/RHost.java",
        READER_HOST,
        "f()",
        &bad_comment,
        "invalid default expression",
    );
}
