// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `default_expr.rs`: parsing, checking, typing,
//! rendering, checked vs unchecked exceptions, and nesting limits.

use vlie_ide_change_signature::refactor_signature::ChangeSignatureOptions;
use vlie_ide_change_signature::refactor_signature::options::ParameterChange;

use super::{added_param, apply_options, assert_changes, assert_options_refuses, assert_refuses};

const BASE: &str = "\
package p;
import java.io.*;
import java.util.*;
import java.util.function.*;
public class Base {
    public static final int LIMIT = 10;
    public static final String LABEL = \"ok\";
    public static final Object ANY = \"hello\";
    public static int[] NUMS = {1, 2, 3};
    public enum Mode { FAST, SAFE }
    public static class Item {
        public final int id;
        public Item() { this.id = 0; }
        public Item(int id) { this.id = id; }
    }
    public static int makeInt() { return 7; }
    public static String format(int n) { return String.valueOf(n); }
    public static int riskyChecked() throws IOException { return 1; }
    public static int riskyCustomChecked() throws CustomChecked { return 1; }
    public static int riskyRuntime() throws IllegalArgumentException { return 1; }
    public static int riskyError() throws AssertionError { return 1; }
    public static int riskyCustomUnchecked() throws CustomUnchecked { return 1; }
    public static class CustomChecked extends Exception {}
    public static class CustomUnchecked extends RuntimeException {}
    public void f() {}
    void localCall() { f(); }
}
// file: p/Caller.java
package p;
class Caller {
    void use(Base b) { b.f(); }
}";

#[test]
fn primitive_literals_and_widening_succeed_across_callers() {
    for (param, expected_local, expected_caller) in [
        ("boolean flag = true", "f(true);", "b.f(true);"),
        ("boolean flag = false", "f(false);", "b.f(false);"),
        ("byte b = (byte) 7", "f((byte) 7);", "b.f((byte) 7);"),
        ("short s = (short) 12", "f((short) 12);", "b.f((short) 12);"),
        ("char c = 'Z'", "f('Z');", "b.f('Z');"),
        ("int n = 42", "f(42);", "b.f(42);"),
        ("int n = 0x2A", "f(0x2A);", "b.f(0x2A);"),
        ("int n = 0b1010", "f(0b1010);", "b.f(0b1010);"),
        ("int n = 077", "f(077);", "b.f(077);"),
        ("int n = 1_000", "f(1_000);", "b.f(1_000);"),
        ("long l = 100L", "f(100L);", "b.f(100L);"),
        ("long l = 42", "f(42);", "b.f(42);"),
        ("float fl = 1.5f", "f(1.5f);", "b.f(1.5f);"),
        ("float fl = 3", "f(3);", "b.f(3);"),
        ("double d = 2.5", "f(2.5);", "b.f(2.5);"),
        ("double d = 1.5f", "f(1.5f);", "b.f(1.5f);"),
        ("double d = 9", "f(9);", "b.f(9);"),
    ] {
        assert_changes(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            &[expected_local, expected_caller],
        );
    }
}

#[test]
fn strings_text_blocks_and_null_for_reference_types() {
    for (param, expected) in [
        ("String s = \"hello\"", "b.f(\"hello\");"),
        ("String s = \"\"", "b.f(\"\");"),
        ("String s = null", "b.f(null);"),
        ("Object o = null", "b.f(null);"),
        ("List<String> xs = null", "b.f(null);"),
        ("int[] arr = null", "b.f(null);"),
        ("String s = \"\"\"\n  hi\"\"\"", "b.f(\"\"\"\n  hi\"\"\");"),
    ] {
        assert_changes(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn null_is_refused_for_primitive_parameters() {
    for param in [
        "int n = null",
        "boolean flag = null",
        "double d = null",
        "char c = null",
        "byte b = null",
    ] {
        assert_refuses(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            "is not assignable",
        );
    }
}

#[test]
fn lossy_narrowing_conversions_refuse_with_cast_hint() {
    for param in [
        "byte b = 1",
        "short s = 1",
        "char c = 65",
        "int n = 1L",
        "float fl = 1.5",
        "long l = 2.0",
    ] {
        assert_refuses(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            "so cast it",
        );
    }
}

#[test]
fn type_mismatch_refuses_incompatible_defaults() {
    for param in [
        "int n = \"text\"",
        "boolean flag = 0",
        "String s = 123",
        "String s = true",
        "List<String> xs = new ArrayList<Integer>()",
        "Base.Item item = \"not-an-item\"",
        "int[] arr = \"nope\"",
    ] {
        assert_refuses(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            "is not assignable",
        );
    }
}

#[test]
fn boxing_and_unboxing_defaults_compile_cleanly() {
    for (param, expected) in [
        ("Integer n = 5", "b.f(5);"),
        ("Boolean flag = true", "b.f(true);"),
        ("Long l = 10L", "b.f(10L);"),
        ("Double d = 3.25", "b.f(3.25);"),
        ("int n = Integer.valueOf(5)", "b.f(Integer.valueOf(5));"),
        ("boolean flag = Boolean.TRUE", "b.f(Boolean.TRUE);"),
    ] {
        assert_changes(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn object_creation_and_arrays_render_at_every_caller() {
    for (param, expected) in [
        ("Base.Item it = new Base.Item()", "b.f(new Item());"),
        ("Base.Item it = new Base.Item(3)", "b.f(new Item(3));"),
        (
            "List<String> xs = new ArrayList<>()",
            "b.f(new ArrayList<>());",
        ),
        (
            "Map<String, Integer> m = new HashMap<>()",
            "b.f(new HashMap<>());",
        ),
        ("int[] a = new int[4]", "b.f(new int[4]);"),
        ("int[] a = new int[] {1, 2}", "b.f(new int[] {1, 2});"),
        ("int[][] m = new int[2][3]", "b.f(new int[2][3]);"),
        (
            "String[] ss = new String[] {\"a\", \"b\"}",
            "b.f(new String[] {\"a\", \"b\"});",
        ),
        ("Class<?> c = String.class", "b.f(String.class);"),
        ("Class<?> c = int.class", "b.f(int.class);"),
    ] {
        assert_changes(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn static_fields_enums_methods_and_casts_qualify_for_callers() {
    for (param, expected) in [
        ("int n = LIMIT", "b.f(Base.LIMIT);"),
        ("String s = LABEL", "b.f(Base.LABEL);"),
        ("Base.Mode m = Base.Mode.FAST", "b.f(Mode.FAST);"),
        ("int n = makeInt()", "b.f(Base.makeInt());"),
        ("String s = format(LIMIT)", "b.f(Base.format(Base.LIMIT));"),
        ("String s = (String) ANY", "b.f((String) Base.ANY);"),
        ("Object o = (Object) LABEL", "b.f((Object) Base.LABEL);"),
        ("int n = NUMS[0]", "b.f(Base.NUMS[0]);"),
        ("int n = NUMS.length", "b.f(Base.NUMS.length);"),
    ] {
        assert_changes(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn lambdas_method_refs_binary_and_ternary_expressions() {
    for (param, expected) in [
        ("Runnable r = () -> {}", "b.f(() -> {});"),
        ("IntUnaryOperator op = x -> x + 1", "b.f(x -> x + 1);"),
        (
            "Supplier<Integer> sup = Base::makeInt",
            "b.f(Base::makeInt);",
        ),
        (
            "Function<String, Integer> fn = Integer::parseInt",
            "b.f(Integer::parseInt);",
        ),
        ("int n = 1 + 2 * 3", "b.f(1 + 2 * 3);"),
        ("int n = (1 + 2) * 3", "b.f((1 + 2) * 3);"),
        ("String s = LABEL + LIMIT", "b.f(Base.LABEL + Base.LIMIT);"),
        ("int n = LIMIT > 5 ? 1 : 0", "b.f(Base.LIMIT > 5 ? 1 : 0);"),
        (
            "boolean ok = LIMIT > 0 && LABEL.length() > 0",
            "b.f(Base.LIMIT > 0 && Base.LABEL.length() > 0);",
        ),
    ] {
        assert_changes(
            "p/Base.java",
            BASE,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn empty_and_whitespace_default_values_are_refused() {
    for raw in ["", "   ", "\t\n  "] {
        let opts = added_param("int", "x", raw);
        assert_options_refuses(
            "p/Base.java",
            BASE,
            "f()",
            &opts,
            "default argument expression must not be empty",
        );
    }
}

#[test]
fn multiple_expressions_in_default_value_are_refused() {
    for raw in ["1, 2", "1, 2, 3", "\"a\", \"b\""] {
        let opts = added_param("int", "x", raw);
        assert_options_refuses(
            "p/Base.java",
            BASE,
            "f()",
            &opts,
            "must be a single expression",
        );
    }
}

#[test]
fn unparseable_and_injected_default_expressions_are_refused() {
    for raw in [
        "1 +",
        ")(",
        "\"unterminated",
        "1); f(2",
        "1; int y = 2",
        "class Foo {}",
        "return 1",
    ] {
        let opts = added_param("int", "x", raw);
        assert_options_refuses(
            "p/Base.java",
            BASE,
            "f()",
            &opts,
            "invalid default expression",
        );
    }
}

#[test]
fn deeply_nested_parentheses_and_sums_hit_depth_limit() {
    let deep_parens = format!("{}1{}", "(".repeat(140), ")".repeat(140));
    let opts = added_param("int", "x", &deep_parens);
    assert_options_refuses("p/Base.java", BASE, "f()", &opts, "nests too deeply");

    let deep_sum = vec!["1"; 200].join(" + ");
    let opts_sum = added_param("int", "x", &deep_sum);
    assert_options_refuses("p/Base.java", BASE, "f()", &opts_sum, "nests too deeply");

    // Shallow nesting stays within the limit and succeeds.
    let shallow_parens = format!("{}1{}", "(".repeat(10), ")".repeat(10));
    let opts_ok = added_param("int", "x", &shallow_parens);
    let rendered = apply_options("p/Base.java", BASE, "f()", &opts_ok)
        .expect("shallow parenthesized default succeeds");
    assert!(
        rendered.contains(&format!("b.f({shallow_parens});")),
        "{rendered}"
    );
}

#[test]
fn checked_exception_in_default_is_refused_when_caller_does_not_handle_it() {
    let src = "\
package p;
import java.io.IOException;
public class Svc {
    public static int load() throws IOException { return 1; }
    public static int custom() throws CustomEx { return 2; }
    public void f() {}
}
// file: p/CustomEx.java
package p;
public class CustomEx extends Exception {}
// file: p/Use.java
package p;
class Use {
    void run(Svc s) { s.f(); }
}";
    assert_refuses(
        "p/Svc.java",
        src,
        "f()",
        &[("parameters", "int x = load()")],
        "IOException",
    );
    assert_refuses(
        "p/Svc.java",
        src,
        "f()",
        &[("parameters", "int x = custom()")],
        "CustomEx",
    );
}

#[test]
fn checked_exception_in_default_succeeds_when_all_callers_handle_it() {
    let src = "\
package p;
import java.io.IOException;
public class Svc {
    public static int load() throws IOException { return 1; }
    public static int custom() throws CustomEx { return 2; }
    public void f() {}
}
// file: p/CustomEx.java
package p;
public class CustomEx extends Exception {}
// file: p/Use.java
package p;
import java.io.IOException;
class Use {
    void throwing(Svc s) throws IOException, CustomEx { s.f(); }
    void catching(Svc s) {
        try { s.f(); } catch (Exception e) {}
    }
}";
    assert_changes(
        "p/Svc.java",
        src,
        "f()",
        &[("parameters", "int x = load()")],
        &["s.f(Svc.load());"],
    );
    assert_changes(
        "p/Svc.java",
        src,
        "f()",
        &[("parameters", "int x = custom()")],
        &["s.f(Svc.custom());"],
    );
    // Delegating overload declares the checked exception from the default.
    assert_changes(
        "p/Svc.java",
        src,
        "f()",
        &[
            ("parameters", "int x = load()"),
            ("keep_delegating_overload", "true"),
        ],
        &["public void f() throws IOException { f(Svc.load()); }"],
    );
}

#[test]
fn unchecked_exceptions_in_default_do_not_require_caller_handling() {
    let src = "\
package p;
public class Svc {
    public static int rt() throws IllegalArgumentException { return 1; }
    public static int err() throws AssertionError { return 2; }
    public static int customRt() throws MyRt { return 3; }
    public void f() {}
}
// file: p/MyRt.java
package p;
public class MyRt extends RuntimeException {}
// file: p/Use.java
package p;
class Use {
    void run(Svc s) { s.f(); }
}";
    for (param, expected) in [
        ("int x = rt()", "s.f(Svc.rt());"),
        ("int x = err()", "s.f(Svc.err());"),
        ("int x = customRt()", "s.f(Svc.customRt());"),
    ] {
        assert_changes(
            "p/Svc.java",
            src,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn cross_package_caller_receives_qualified_or_imported_types_for_default() {
    let src = "\
package p;
import java.util.ArrayList;
import java.util.List;
public class Api {
    public static final int DEFAULT_COUNT = 5;
    public static class Config {
        public Config() {}
    }
    public void f() {}
}
// file: q/Client.java
package q;
import p.Api;
public class Client {
    void call(Api api) { api.f(); }
}";
    assert_changes(
        "p/Api.java",
        src,
        "f()",
        &[("parameters", "int n = DEFAULT_COUNT")],
        &["api.f(Api.DEFAULT_COUNT);"],
    );
    assert_changes(
        "p/Api.java",
        src,
        "f()",
        &[("parameters", "Api.Config cfg = new Api.Config()")],
        &["new Config()", "api.f("],
    );
    assert_changes(
        "p/Api.java",
        src,
        "f()",
        &[("parameters", "List<String> xs = new ArrayList<>()")],
        &["import java.util.ArrayList;", "api.f(new ArrayList<>());"],
    );
}

#[test]
fn multiple_added_parameters_each_check_and_render_their_defaults() {
    let opts = ChangeSignatureOptions {
        parameters: Some(vec![
            ParameterChange::Added {
                ty: "int".into(),
                name: "count".into(),
                default_value: "LIMIT".into(),
                is_vararg: false,
            },
            ParameterChange::Added {
                ty: "String".into(),
                name: "tag".into(),
                default_value: "format(1)".into(),
                is_vararg: false,
            },
            ParameterChange::Added {
                ty: "boolean".into(),
                name: "active".into(),
                default_value: "true".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    let rendered = apply_options("p/Base.java", BASE, "f()", &opts)
        .expect("three added parameters with valid defaults");
    assert!(
        rendered.contains("public void f(int count, String tag, boolean active)"),
        "{rendered}"
    );
    assert!(
        rendered.contains("b.f(Base.LIMIT, Base.format(1), true);"),
        "{rendered}"
    );
}

#[test]
fn lambda_default_refuses_name_clash_with_caller_and_delegating_overload() {
    let src = "\
package p;
import java.util.function.Function;
public class Box {
    public void f(int item) {}
    void call() {
        int val = 0;
        f(val);
    }
}";
    assert_refuses(
        "p/Box.java",
        src,
        "f(int item)",
        &[(
            "parameters",
            "#0 int item, Function<String, String> fn = val -> val",
        )],
        "already has a variable `val`",
    );
    assert_refuses(
        "p/Box.java",
        src,
        "f(int item)",
        &[
            (
                "parameters",
                "#0 int item, Function<String, String> fn = item -> item",
            ),
            ("keep_delegating_overload", "true"),
        ],
        "already has a variable `item`",
    );
    assert_changes(
        "p/Box.java",
        src,
        "f(int item)",
        &[(
            "parameters",
            "#0 int item, Function<String, String> fn = s -> s",
        )],
        &["f(val, s -> s);"],
    );
}

#[test]
fn constructor_default_argument_checks_and_renders_at_new_and_super_calls() {
    let src = "\
package p;
public class Parent {
    public static final String KIND = \"default\";
    public Parent() {}
}
// file: p/Child.java
package p;
public class Child extends Parent {
    public Child() { super(); }
    static Parent make() { return new Parent(); }
}";
    assert_changes(
        "p/Parent.java",
        src,
        "Parent()",
        &[("parameters", "String kind = KIND")],
        &[
            "public Parent(String kind)",
            "super(Parent.KIND);",
            "new Parent(Parent.KIND);",
        ],
    );
}

#[test]
fn override_family_updates_every_declaration_and_caller_with_default() {
    let src = "\
package p;
public interface Worker {
    int DEFAULT_STEP = 2;
    void run();
    void stop();
}
// file: p/Impl.java
package p;
public class Impl implements Worker {
    @Override
    public void run() {}
    @Override
    public void stop() {}
}
// file: p/Use.java
package p;
class Use {
    void go(Worker w, Impl i) {
        w.run();
        i.run();
    }
}";
    assert_changes(
        "p/Worker.java",
        src,
        "run()",
        &[("parameters", "int step = DEFAULT_STEP")],
        &[
            "void run(int step);",
            "public void run(int step) {}",
            "w.run(Worker.DEFAULT_STEP);",
            "i.run(Worker.DEFAULT_STEP);",
        ],
    );
}

#[test]
fn leading_and_trailing_whitespace_around_default_is_trimmed() {
    let opts = added_param("int", "n", "   LIMIT + 1   ");
    let rendered =
        apply_options("p/Base.java", BASE, "f()", &opts).expect("trimmed default expression");
    assert!(rendered.contains("b.f(Base.LIMIT + 1);"), "{rendered}");
}

#[test]
fn untyped_or_error_typed_subexpression_refuses_cleanly() {
    assert_refuses(
        "p/Base.java",
        BASE,
        "f()",
        &[("parameters", "int x = missingMethod()")],
        "doesn't compile",
    );
    assert_refuses(
        "p/Base.java",
        BASE,
        "f()",
        &[("parameters", "Object x = new UnknownType()")],
        "Cannot resolve type",
    );
}

#[test]
fn lambda_with_block_throwing_unchecked_exception_succeeds() {
    let src = "\
package p;
import java.util.function.Supplier;
public class Holder {
    public void f() {}
    void use() { f(); }
}";
    assert_changes(
        "p/Holder.java",
        src,
        "f()",
        &[(
            "parameters",
            "Supplier<String> s = () -> { throw new IllegalStateException(); }",
        )],
        &["f(() -> { throw new IllegalStateException(); });"],
    );
}
