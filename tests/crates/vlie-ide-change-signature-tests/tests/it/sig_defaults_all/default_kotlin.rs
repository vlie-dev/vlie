// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public-API tests covering `default_kotlin.rs`: translating Java default
//! argument expressions to Kotlin at Kotlin call sites.

use super::{assert_changes, assert_refuses};

const KT_HOST: &str = "\
package p;
import java.io.*;
import java.util.*;
import java.util.function.*;
public class Host {
    public static final int NUM = 7;
    public static final byte BYTE_VAL = 2;
    public static final short SHORT_VAL = 3;
    public static final char CH = 'A';
    public static final long LONG_VAL = 9L;
    public static final float FLOAT_VAL = 1.5f;
    public static final double DOUBLE_VAL = 2.5;
    public static final boolean FLAG = true;
    public static final String TEXT = \"hi\";
    public static final Object OBJ = \"x\";
    public enum Color { RED, BLUE }
    public static class Tag {
        public Tag() {}
        public Tag(double d) {}
        public Tag(String s, long l) {}
    }
    public static class Box<T> {
        public Box(T value) {}
    }
    public static int compute(int x) { return x; }
    public static long widen(double d) { return (long) d; }
    public static <T> T identity(T v) { return v; }
    public static int val = 1;
    public static int is() { return 2; }
    public static int object() { return 3; }
    public void f() {}
}
// file: q/Caller.kt
package q
import p.Host
fun call(h: Host) {
    h.f()
}";

#[test]
fn integer_literals_in_all_radices_and_extremes_translate_to_kotlin() {
    for (param, expected) in [
        ("int x = 0", "h.f(0)"),
        ("int x = 42", "h.f(42)"),
        ("int x = 1_000_000", "h.f(1000000)"),
        ("int x = 0x1F", "h.f(31)"),
        ("int x = 0XFF", "h.f(255)"),
        ("int x = 010", "h.f(8)"),
        ("int x = 0b1010", "h.f(10)"),
        ("int x = 0B1111", "h.f(15)"),
        ("int x = 0xFFFFFFFF", "h.f(-1)"),
        ("int x = -2147483648", "h.f(Int.MIN_VALUE)"),
        ("long x = 10L", "h.f(10L)"),
        ("long x = 10l", "h.f(10L)"),
        ("long x = 0x10L", "h.f(16L)"),
        ("long x = 0b100L", "h.f(4L)"),
        ("long x = 010L", "h.f(8L)"),
        ("long x = -9223372036854775808L", "h.f(Long.MIN_VALUE)"),
        ("long x = 42", "h.f(42)"),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn integer_and_real_literals_widen_to_float_and_double_in_kotlin() {
    for (param, expected) in [
        ("float x = 0", "h.f(0f)"),
        ("float x = 5", "h.f(5f)"),
        ("float x = 1.5f", "h.f(1.5f)"),
        ("float x = 1.F", "h.f(1.0f)"),
        ("float x = 1e2f", "h.f(1e2f)"),
        ("double x = 0", "h.f(0.0)"),
        ("double x = 7", "h.f(7.0)"),
        ("double x = 1d", "h.f(1.0)"),
        ("double x = 1D", "h.f(1.0)"),
        ("double x = 2.", "h.f(2.0)"),
        ("double x = 2.5", "h.f(2.5)"),
        ("double x = 1e3", "h.f(1e3)"),
        ("double x = 1.5f", "h.f(1.5f.toDouble())"),
        ("double x = 2.f", "h.f(2.0f.toDouble())"),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn hex_floating_point_literals_are_refused_for_kotlin_callers() {
    for param in ["double x = 0x1.0p0", "float x = 0X1.8p1f"] {
        assert_refuses(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            "cannot be translated to Kotlin",
        );
    }
}

#[test]
fn booleans_null_chars_and_char_widening_translate_to_kotlin() {
    for (param, expected) in [
        ("boolean x = true", "h.f(true)"),
        ("boolean x = false", "h.f(false)"),
        ("String x = null", "h.f(null)"),
        ("Object x = null", "h.f(null)"),
        ("char x = 'a'", "h.f('a')"),
        ("char x = '\\n'", r"h.f('\n')"),
        ("char x = '\\t'", r"h.f('\t')"),
        ("char x = '\\r'", r"h.f('\r')"),
        ("char x = '\\b'", r"h.f('\b')"),
        ("char x = '\\''", r"h.f('\'')"),
        ("char x = '\\\\'", r"h.f('\\')"),
        ("char x = '$'", r"h.f('\$')"),
        ("char x = '\\0'", r"h.f('\u0000')"),
        ("char x = '\\f'", r"h.f('\u000C')"),
        ("int x = 'a'", "h.f('a'.code)"),
        ("long x = 'a'", "h.f('a'.code.toLong())"),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn string_literals_and_text_blocks_escape_kotlin_special_chars() {
    for (param, expected) in [
        ("String x = \"hello\"", r#"h.f("hello")"#),
        ("String x = \"\"", r#"h.f("")"#),
        ("String x = \"$price\"", r#"h.f("\$price")"#),
        ("String x = \"a\\nb\\tc\\rd\"", r#"h.f("a\nb\tc\rd")"#),
        (
            "String x = \"quote:\\\" slash:\\\\\"",
            r#"h.f("quote:\" slash:\\")"#,
        ),
        ("String x = \"\\b\\f\"", r#"h.f("\b\u000C")"#),
        (
            "String x = \"\"\"\n  line1\n  $var\n  \"\"\"",
            r#"h.f("line1\n\$var\n")"#,
        ),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn unary_prefix_operators_and_spacing_in_kotlin() {
    for (param, expected) in [
        ("int x = -5", "h.f(-5)"),
        ("int x = +5", "h.f(+5)"),
        ("int x = -(-5)", "h.f(-(-5))"),
        ("int x = - -NUM", "h.f(- -Host.NUM)"),
        ("int x = + -5", "h.f(+ -5)"),
        ("int x = - +5", "h.f(- +5)"),
        ("boolean x = !true", "h.f(!true)"),
        ("boolean x = !FLAG", "h.f(!Host.FLAG)"),
        ("double x = -1.5", "h.f(-1.5)"),
        ("double x = -3", "h.f(-3.0)"),
        ("double x = +3", "h.f(+3.0)"),
        ("float x = -2", "h.f(-2f)"),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn unary_operators_unsupported_in_kotlin_are_refused() {
    for param in ["int x = ~1", "int x = +'a'", "int x = -'a'"] {
        assert_refuses(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            "cannot be translated to Kotlin",
        );
    }
}

#[test]
fn parenthesized_and_same_type_binary_expressions_translate_to_kotlin() {
    for (param, expected) in [
        ("int x = (42)", "h.f((42))"),
        ("double x = (5)", "h.f((5.0))"),
        ("int x = 1 + 2", "h.f(1 + 2)"),
        ("int x = 5 - 3", "h.f(5 - 3)"),
        ("int x = 2 * 4", "h.f(2 * 4)"),
        ("int x = 8 / 2", "h.f(8 / 2)"),
        ("int x = 9 % 4", "h.f(9 % 4)"),
        ("long x = 1L + 2L", "h.f(1L + 2L)"),
        ("long x = 10L - 3L", "h.f(10L - 3L)"),
        ("boolean x = true && false", "h.f(true && false)"),
        ("boolean x = true || false", "h.f(true || false)"),
        ("String x = \"a\" + \"b\"", r#"h.f("a" + "b")"#),
        ("String x = \"n=\" + 1", r#"h.f("n=" + 1)"#),
        ("String x = TEXT + NUM", "h.f(Host.TEXT + Host.NUM)"),
        ("long x = 1 + 2", "h.f((1 + 2).toLong())"),
        ("double x = 1 + 2", "h.f((1 + 2).toDouble())"),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn unsupported_binary_expressions_are_refused_for_kotlin_callers() {
    for param in [
        "long x = 1 + 2L",
        "double x = 1.0 + 2.0",
        "String x = 1 + \"a\"",
        "int x = 1 & 2",
        "int x = 1 | 2",
        "int x = 1 ^ 2",
        "int x = 1 << 2",
        "int x = 8 >> 1",
        "int x = 8 >>> 1",
        "boolean x = 1 < 2",
        "boolean x = 1 == 2",
    ] {
        assert_refuses(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            "cannot be translated to Kotlin",
        );
    }
}

#[test]
fn numeric_casts_and_conversions_cover_all_primitive_pairs() {
    for (param, expected) in [
        ("byte x = (byte) 1", "h.f(1.toByte())"),
        ("short x = (short) 2", "h.f(2.toShort())"),
        ("int x = (int) 1", "h.f(1)"),
        ("long x = (long) 1", "h.f(1.toLong())"),
        ("float x = (float) 1", "h.f(1.toFloat())"),
        ("double x = (double) 1", "h.f(1.toDouble())"),
        ("char x = (char) 65", "h.f(65.toChar())"),
        (
            "char x = (char) LONG_VAL",
            "h.f(Host.LONG_VAL.toInt().toChar())",
        ),
        (
            "char x = (char) DOUBLE_VAL",
            "h.f(Host.DOUBLE_VAL.toInt().toChar())",
        ),
        (
            "char x = (char) BYTE_VAL",
            "h.f(Host.BYTE_VAL.toInt().toChar())",
        ),
        ("int x = (int) CH", "h.f(Host.CH.code)"),
        ("long x = (long) CH", "h.f(Host.CH.code.toLong())"),
        ("double x = (double) CH", "h.f(Host.CH.code.toDouble())"),
        ("byte x = (byte) CH", "h.f(Host.CH.code.toByte())"),
        (
            "byte x = (byte) FLOAT_VAL",
            "h.f(Host.FLOAT_VAL.toInt().toByte())",
        ),
        (
            "short x = (short) DOUBLE_VAL",
            "h.f(Host.DOUBLE_VAL.toInt().toShort())",
        ),
        ("int x = (int) DOUBLE_VAL", "h.f(Host.DOUBLE_VAL.toInt())"),
        ("long x = NUM", "h.f(Host.NUM.toLong())"),
        ("double x = SHORT_VAL", "h.f(Host.SHORT_VAL.toDouble())"),
        ("byte x = (byte) -1", "h.f((-1).toByte())"),
        ("long x = (long) (1 + 2)", "h.f((1 + 2).toLong())"),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn mapped_java_classes_and_boxed_primitives_use_fqn_in_kotlin() {
    for (param, expected) in [
        (
            "int x = Integer.MAX_VALUE",
            "h.f(java.lang.Integer.MAX_VALUE)",
        ),
        (
            "long x = Integer.MIN_VALUE",
            "h.f(java.lang.Integer.MIN_VALUE.toLong())",
        ),
        ("long x = Long.MAX_VALUE", "h.f(java.lang.Long.MAX_VALUE)"),
        ("Boolean x = Boolean.TRUE", "h.f(java.lang.Boolean.TRUE)"),
        (
            "String x = String.valueOf(5)",
            "h.f(java.lang.String.valueOf(5))",
        ),
        (
            "List<Integer> x = List.of(1, 2)",
            "h.f(java.util.List.of(1, 2))",
        ),
        (
            "Set<String> x = Set.of(\"a\")",
            r#"h.f(java.util.Set.of("a"))"#,
        ),
        (
            "Map<String, Integer> x = Map.of()",
            "h.f(java.util.Map.of())",
        ),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn non_mapped_classes_enums_and_kotlin_keyword_members() {
    for (param, expected) in [
        (
            "Optional<String> x = Optional.empty()",
            "h.f(Optional.empty())",
        ),
        ("InputStream x = System.in", "h.f(System.`in`)"),
        ("Host.Color x = Host.Color.RED", "Color.RED)"),
        ("int x = val", "h.f(Host.`val`)"),
        ("int x = is()", "h.f(Host.`is`())"),
        ("int x = object()", "h.f(Host.`object`())"),
        ("int x = compute(NUM)", "h.f(Host.compute(Host.NUM))"),
        ("long x = widen(3)", "h.f(Host.widen(3.0))"),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn constructor_creation_translates_to_kotlin_with_type_and_arg_conversion() {
    for (param, expected) in [
        ("Host.Tag x = new Host.Tag()", "Tag())"),
        ("Host.Tag x = new Host.Tag(4)", "Tag(4.0))"),
        ("Host.Tag x = new Host.Tag(\"k\", 5)", r#"Tag("k", 5))"#),
        (
            "Host.Box<String> x = new Host.Box<String>(\"a\")",
            r#"Box<String?>("a"))"#,
        ),
    ] {
        assert_changes(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            &[expected],
        );
    }
}

#[test]
fn raw_generic_creation_is_refused_for_kotlin_callers() {
    assert_refuses(
        "p/Host.java",
        KT_HOST,
        "f()",
        &[("parameters", "List x = new ArrayList()")],
        "cannot be translated to Kotlin",
    );
}

#[test]
fn untranslatable_java_forms_are_refused_when_kotlin_caller_exists() {
    for param in [
        "Runnable x = () -> {}",
        "Supplier<Integer> x = Host::is",
        "int x = true ? 1 : 2",
        "int[] x = new int[2]",
        "int[] x = new int[] {1, 2}",
        "String x = (String) OBJ",
        "boolean x = OBJ instanceof String",
        "Class<?> x = String.class",
        "String x = Host.<String>identity(\"a\")",
        "int x = TEXT.length()",
    ] {
        assert_refuses(
            "p/Host.java",
            KT_HOST,
            "f()",
            &[("parameters", param)],
            "cannot be translated to Kotlin",
        );
    }
}

#[test]
fn mixed_java_and_kotlin_callers_each_receive_native_syntax() {
    let src = "\
package p;
import java.util.*;
public class Service {
    public static final int BASE = 10;
    public void send() {}
}
// file: q/JavaCaller.java
package q;
import p.Service;
public class JavaCaller {
    void go(Service s) { s.send(); }
}
// file: r/KotlinCaller.kt
package r
import p.Service
fun go(s: Service) {
    s.send()
}";
    assert_changes(
        "p/Service.java",
        src,
        "send()",
        &[("parameters", "long limit = BASE")],
        &["s.send(Service.BASE);", "s.send(Service.BASE.toLong())"],
    );
    assert_changes(
        "p/Service.java",
        src,
        "send()",
        &[("parameters", "double ratio = 1d")],
        &["s.send(1d);", "s.send(1.0)"],
    );
    assert_changes(
        "p/Service.java",
        src,
        "send()",
        &[("parameters", "String tag = \"$id\"")],
        &[r#"s.send("$id");"#, r#"s.send("\$id")"#],
    );
    assert_changes(
        "p/Service.java",
        src,
        "send()",
        &[("parameters", "List<Integer> ids = List.of(1)")],
        &["s.send(List.of(1));", "s.send(java.util.List.of(1))"],
    );
}

#[test]
fn kotlin_subclass_and_companion_callers_receive_translated_default() {
    let src = "\
package p;
public class Base {
    public static final int SEED = 3;
    public void work() {}
}
// file: q/Sub.kt
package q
import p.Base
class Sub : Base() {
    fun runOwn() {
        work()
    }
    companion object {
        fun runOn(b: Base) {
            b.work()
        }
    }
}";
    assert_changes(
        "p/Base.java",
        src,
        "work()",
        &[("parameters", "long seed = SEED")],
        &["work(Base.SEED.toLong())", "b.work(Base.SEED.toLong())"],
    );
}

#[test]
fn kotlin_extension_function_caller_receives_translated_default() {
    let src = "\
package p;
public class Target {
    public void ping() {}
}
// file: q/Ext.kt
package q
import p.Target
fun Target.pingTwice() {
    ping()
    this.ping()
}";
    assert_changes(
        "p/Target.java",
        src,
        "ping()",
        &[("parameters", "double delay = 5")],
        &["ping(5.0)", "this.ping(5.0)"],
    );
}

#[test]
fn kotlin_caller_with_delegating_overload_leaves_kotlin_call_unchanged() {
    let src = "\
package p;
public class Service {
    public void run() {}
}
// file: q/Use.kt
package q
import p.Service
fun go(s: Service) = s.run()";
    // Even an untranslatable Java lambda succeeds when keeping a delegating
    // overload because the Kotlin caller keeps calling the old 0-arg overload.
    assert_changes(
        "p/Service.java",
        src,
        "run()",
        &[
            ("parameters", "Runnable r = () -> {}"),
            ("keep_delegating_overload", "true"),
        ],
        &[
            "public void run() { run(() -> {}); }",
            "fun go(s: Service) = s.run()",
        ],
    );
}

#[test]
fn kotlin_caller_same_package_as_java_declaration_omits_redundant_package() {
    let src = "\
package p;
public class Service {
    public static final int CODE = 9;
    public void exec() {}
}
// file: p/Use.kt
package p
fun run(s: Service) = s.exec()";
    assert_changes(
        "p/Service.java",
        src,
        "exec()",
        &[("parameters", "int code = CODE")],
        &["s.exec(Service.CODE)"],
    );
}

#[test]
fn kotlin_nullable_and_non_null_annotated_java_param_defaults() {
    let src = "\
package p;
public class Service {
    public static String make() { return \"ok\"; }
    public void accept() {}
}
// file: q/Use.kt
package q
import p.Service
fun run(s: Service) {
    s.accept()
}";
    assert_changes(
        "p/Service.java",
        src,
        "accept()",
        &[("parameters", "String s = null")],
        &["s.accept(null)"],
    );
    assert_changes(
        "p/Service.java",
        src,
        "accept()",
        &[("parameters", "String s = make()")],
        &["s.accept(Service.make())"],
    );
}

#[test]
fn kotlin_call_with_nested_static_calls_and_casts() {
    assert_changes(
        "p/Host.java",
        KT_HOST,
        "f()",
        &[("parameters", "long x = compute(NUM + 1)")],
        &["h.f(Host.compute(Host.NUM + 1).toLong())"],
    );
    assert_changes(
        "p/Host.java",
        KT_HOST,
        "f()",
        &[("parameters", "short x = (short) compute((int) DOUBLE_VAL)")],
        &["h.f(Host.compute(Host.DOUBLE_VAL.toInt()).toShort())"],
    );
}

#[test]
fn kotlin_caller_refuses_inaccessible_private_java_member() {
    let src = "\
package p;
public class Secret {
    private static final int HIDDEN = 1;
    public void f() {}
}
// file: q/Use.kt
package q
import p.Secret
fun run(s: Secret) = s.f()";
    assert_refuses(
        "p/Secret.java",
        src,
        "f()",
        &[("parameters", "int x = HIDDEN")],
        "can't access",
    );
}
