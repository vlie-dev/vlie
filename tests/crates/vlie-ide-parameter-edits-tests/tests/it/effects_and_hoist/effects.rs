// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `change_signature::effects`: `Effects` algebra, Java and
//! Kotlin expression effect classification, `of_callee`, `relies_on`,
//! `receiver_class`, `results`, `tokens`, `strip_parens`, and `is_primitive`.

use vlie_ide_parameter_edits::change_signature::Refusal;
use vlie_ide_parameter_edits::change_signature::effects::{
    Effects, receiver_class, results, strip_parens, tokens,
};
use vlie_parse_queries::queries::full_cst;
use vlie_syntax_kind::SyntaxKind;

use crate::support::{
    RIGHT, call_syntax_nth, check, evaluation, find_node_containing, find_node_text, refused,
    workspace,
};

fn eval_expr(name: &str, source: &str, kind: SyntaxKind, text: &str) -> Effects {
    let writer = workspace(name, source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);
    let node = find_node_text(&root, kind, text);
    ev.of(&node)
}

#[test]
fn effects_algebra_constants_and_combinators() {
    assert!(!Effects::NONE.matter());
    assert!(Effects::NONE.is_steady());
    assert!(!Effects::NONE.order_matters(Effects::NONE));
    assert!(!Effects::NONE.order_matters(Effects::THROW));
    assert!(!Effects::NONE.order_matters(Effects::RUN));

    assert!(Effects::THROW.matter());
    assert!(!Effects::THROW.is_steady());
    assert!(!Effects::THROW.order_matters(Effects::THROW));
    assert!(Effects::THROW.order_matters(Effects::RUN));
    assert!(Effects::RUN.order_matters(Effects::THROW));

    assert!(Effects::RUN.matter());
    assert!(!Effects::RUN.is_steady());
    assert!(Effects::RUN.order_matters(Effects::RUN));

    let mut combined = Effects::NONE;
    combined |= Effects::THROW;
    assert_eq!(combined, Effects::THROW);
    combined |= Effects::RUN;
    assert!(combined.matter());
    assert!(!combined.is_steady());
    assert!(combined.order_matters(Effects::THROW));
    assert!(combined.order_matters(Effects::RUN));
}

#[test]
fn effects_local_read_shared_read_and_local_write_ordering() {
    let source = "\
class A {
    int field;
    void g(int x) {
        int a = x;
        int b = this.field;
        int c = (x = 1);
    }
}";
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let local_read = ev.of(&find_node_text(&root, SyntaxKind::NAME_EXPR, "x"));
    let shared_read = ev.of(&find_node_text(
        &root,
        SyntaxKind::FIELD_ACCESS_EXPR,
        "this.field",
    ));
    let local_write = ev.of(&find_node_text(&root, SyntaxKind::ASSIGN_EXPR, "x = 1"));

    assert!(!local_read.matter());
    assert!(local_read.is_steady());
    assert!(!local_read.order_matters(Effects::RUN));
    assert!(!local_read.order_matters(Effects::THROW));
    assert!(!local_read.order_matters(local_read));
    assert!(local_read.order_matters(local_write));
    assert!(local_write.order_matters(local_read));

    assert!(!shared_read.matter());
    assert!(!shared_read.is_steady());
    assert!(shared_read.order_matters(Effects::RUN));
    assert!(Effects::RUN.order_matters(shared_read));
    assert!(!shared_read.order_matters(shared_read));
    assert!(!shared_read.order_matters(Effects::THROW));
    assert!(!shared_read.order_matters(local_write));

    assert!(local_write.matter());
    assert!(!local_write.is_steady());
    assert!(local_write.order_matters(local_write));
    assert!(local_write.order_matters(Effects::THROW));
    assert!(local_write.order_matters(Effects::RUN));
}

#[test]
fn java_pure_expressions_have_no_side_effects() {
    let source = "\
enum E { ONE }
interface F { int apply(String s); }
class Base { final int bf = 1; }
class A extends Base {
    final int ff = 2;
    static final int SF = 3;
    int side() { return 1; }
    void g(Object o, int a, int b, boolean c, String s) {
        Object r1 = (42);
        Object r2 = this;
        int r3 = super.bf;
        Object r4 = String.class;
        boolean r5 = o instanceof String;
        Runnable r6 = () -> side();
        F r7 = String::length;
        Object r8 = E.ONE;
        int r9 = this.ff;
        int r10 = A.SF;
        long r11 = (long) a;
        int r12 = (a + b) * 2 - (a & b) | (a ^ b);
        int r13 = a / 2 + a % 3;
        boolean r14 = c && (a < b) || (a == b);
        boolean r15 = (o == s) && (o != null);
        String r16 = s + a + \"!\";
        int r17 = c ? a : b;
        int r18 = -a + ~b;
    }
}";
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let cases = [
        (SyntaxKind::PAREN_EXPR, "(42)"),
        (SyntaxKind::THIS_EXPR, "this"),
        (SyntaxKind::FIELD_ACCESS_EXPR, "super.bf"),
        (SyntaxKind::CLASS_LITERAL_EXPR, "String.class"),
        (SyntaxKind::INSTANCEOF_EXPR, "o instanceof String"),
        (SyntaxKind::LAMBDA_EXPR, "() -> side()"),
        (SyntaxKind::METHOD_REF_EXPR, "String::length"),
        (SyntaxKind::FIELD_ACCESS_EXPR, "E.ONE"),
        (SyntaxKind::FIELD_ACCESS_EXPR, "this.ff"),
        (SyntaxKind::FIELD_ACCESS_EXPR, "A.SF"),
        (SyntaxKind::CAST_EXPR, "(long) a"),
        (SyntaxKind::BINARY_EXPR, "(a + b) * 2 - (a & b) | (a ^ b)"),
        (SyntaxKind::BINARY_EXPR, "a / 2 + a % 3"),
        (SyntaxKind::BINARY_EXPR, "c && (a < b) || (a == b)"),
        (SyntaxKind::BINARY_EXPR, "(o == s) && (o != null)"),
        (SyntaxKind::BINARY_EXPR, "s + a + \"!\""),
        (SyntaxKind::TERNARY_EXPR, "c ? a : b"),
        (SyntaxKind::BINARY_EXPR, "-a + ~b"),
    ];
    for (kind, text) in cases {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(
            !fx.matter() && fx.is_steady(),
            "expected pure/steady for `{text}`, got {fx:?}"
        );
    }
}

#[test]
fn java_throwing_and_running_expressions() {
    let source = "\
class Box { final int v = 1; }
interface G { int get(); }
class A {
    int f;
    int side() { return 1; }
    void g(Box box, int[] arr, int a, int b, Integer bi, Boolean bb, Object o, String s) {
        G e1 = s::length;
        int e2 = arr[0];
        int e3 = arr.length;
        int e4 = box.v;
        int e5 = a / 0;
        int e6 = a / b;
        int e7 = a % b;
        int e8 = a / 0x1;
        int e9 = bi + 1;
        boolean e10 = bb && true;
        boolean e11 = a == bi;
        int e12 = bb ? 1 : 2;
        int e13 = true ? 1 : bi;
        String e14 = (String) o;
        int e15 = (int) bi;
        int e16 = -bi;
        String e17 = s + o;
        int e18 = side();
        Box e19 = new Box();
        int[] e20 = new int[2];
    }
}";
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let throwing = [
        (SyntaxKind::METHOD_REF_EXPR, "s::length"),
        (SyntaxKind::ARRAY_ACCESS_EXPR, "arr[0]"),
        (SyntaxKind::FIELD_ACCESS_EXPR, "arr.length"),
        (SyntaxKind::FIELD_ACCESS_EXPR, "box.v"),
        (SyntaxKind::BINARY_EXPR, "a / 0"),
        (SyntaxKind::BINARY_EXPR, "a / b"),
        (SyntaxKind::BINARY_EXPR, "a % b"),
        (SyntaxKind::BINARY_EXPR, "a / 0x1"),
        (SyntaxKind::BINARY_EXPR, "bi + 1"),
        (SyntaxKind::BINARY_EXPR, "bb && true"),
        (SyntaxKind::BINARY_EXPR, "a == bi"),
        (SyntaxKind::TERNARY_EXPR, "bb ? 1 : 2"),
        (SyntaxKind::TERNARY_EXPR, "true ? 1 : bi"),
        (SyntaxKind::CAST_EXPR, "(String) o"),
        (SyntaxKind::CAST_EXPR, "(int) bi"),
        (SyntaxKind::UNARY_EXPR, "-bi"),
    ];
    for (kind, text) in throwing {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(fx.matter(), "expected throwing for `{text}`, got {fx:?}");
        assert!(
            !fx.order_matters(Effects::THROW),
            "expected THROW (not RUN) for `{text}`, got {fx:?}"
        );
    }

    let running = [
        (SyntaxKind::BINARY_EXPR, "s + o"),
        (SyntaxKind::CALL_EXPR, "side()"),
        (SyntaxKind::NEW_EXPR, "new Box()"),
        (SyntaxKind::NEW_ARRAY_EXPR, "new int[2]"),
    ];
    for (kind, text) in running {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(
            fx.order_matters(Effects::RUN),
            "expected RUN for `{text}`, got {fx:?}"
        );
    }
}

#[test]
fn java_assignments_and_increments_classify_local_vs_shared_vs_throw() {
    let source = "\
class A {
    int field;
    void g(int a, int b, Integer bi, String s, Object o, int[] arr) {
        int r1 = (a = 1);
        int r2 = (a = bi);
        int r3 = (this.field = 1);
        int r4 = (arr[0] = 1);
        String r5 = (s += \"x\");
        String r6 = (s += o);
        int r7 = (a += 2);
        int r8 = (a /= 2);
        int r9 = (a /= b);
        int r10 = (a %= 0);
        int r11 = (bi += 1);
        int r12 = a++;
        int r13 = ++bi;
        int r14 = this.field++;
    }
}";
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let local_writes = [
        (SyntaxKind::ASSIGN_EXPR, "a = 1"),
        (SyntaxKind::ASSIGN_EXPR, "s += \"x\""),
        (SyntaxKind::ASSIGN_EXPR, "a += 2"),
        (SyntaxKind::ASSIGN_EXPR, "a /= 2"),
        (SyntaxKind::POSTFIX_EXPR, "a++"),
    ];
    for (kind, text) in local_writes {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(fx.matter(), "expected LOCAL_WRITE for `{text}`, got {fx:?}");
        assert!(
            !fx.order_matters(ev.of(&find_node_text(
                &root,
                SyntaxKind::FIELD_ACCESS_EXPR,
                "this.field"
            ))),
            "expected LOCAL_WRITE (not RUN) for `{text}`, got {fx:?}"
        );
    }

    let throwing_writes = [
        (SyntaxKind::ASSIGN_EXPR, "a = bi"),
        (SyntaxKind::ASSIGN_EXPR, "a /= b"),
        (SyntaxKind::ASSIGN_EXPR, "a %= 0"),
        (SyntaxKind::ASSIGN_EXPR, "bi += 1"),
        (SyntaxKind::UNARY_EXPR, "++bi"),
    ];
    for (kind, text) in throwing_writes {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(fx.matter(), "expected write+throw for `{text}`, got {fx:?}");
    }

    let running_writes = [
        (SyntaxKind::ASSIGN_EXPR, "this.field = 1"),
        (SyntaxKind::ASSIGN_EXPR, "arr[0] = 1"),
        (SyntaxKind::ASSIGN_EXPR, "s += o"),
        (SyntaxKind::POSTFIX_EXPR, "this.field++"),
    ];
    for (kind, text) in running_writes {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(
            fx.order_matters(ev.of(&find_node_text(
                &root,
                SyntaxKind::FIELD_ACCESS_EXPR,
                "this.field"
            ))),
            "expected RUN for `{text}`, got {fx:?}"
        );
    }
}

#[test]
fn java_ternary_with_same_boxed_or_reference_types_does_not_unbox() {
    let source = "\
class A {
    void g(boolean c, Integer a, Integer b, String x, String y) {
        Integer r1 = c ? a : b;
        String r2 = c ? x : y;
    }
}";
    let writer = workspace("A.java", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let r1 = ev.of(&find_node_text(
        &root,
        SyntaxKind::TERNARY_EXPR,
        "c ? a : b",
    ));
    let r2 = ev.of(&find_node_text(
        &root,
        SyntaxKind::TERNARY_EXPR,
        "c ? x : y",
    ));
    assert!(!r1.matter());
    assert!(!r2.matter());
}

#[test]
fn kotlin_pure_and_local_expressions() {
    let source = "\
class Box(val v: Int)
fun top(): Int = 1
fun apply(f: (Int) -> Int): Int = f(1)
class A {
    fun side(): Int = 1
    fun g(a: Int, b: Int, c: Boolean, s: String?, box: Box, o: Any?) {
        val imm = 10
        var local = 20
        val r1 = (42)
        val r2 = this
        val r3 = o is String
        val r4 = o as? String
        val r5 = s ?: \"fallback\"
        val r6 = { side() }
        val r7 = fun() { side() }
        val r8 = String::length
        val r9 = ::top
        val r10 = box::v
        val r11 = l@1
        val r12 = @Suppress(\"UNUSED\") 2
        val r13 = if (c) a else b
        val r14 = box.v
        val r15 = (o === s) && (o !== null)
        val r16 = (a == b) && (o == null)
        val r17 = a + b * 2 - a / 3
        val r18 = \"plain $imm ${a + 1}\"
        val r19 = imm
        val r20 = local
        val r21 = apply { it }
    }
}";
    let writer = workspace("A.kt", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let pure = [
        (SyntaxKind::KT_PAREN_EXPR, "(42)"),
        (SyntaxKind::KT_THIS_EXPR, "this"),
        (SyntaxKind::KT_IS_EXPR, "o is String"),
        (SyntaxKind::KT_AS_EXPR, "o as? String"),
        (SyntaxKind::KT_ELVIS_EXPR, "s ?: \"fallback\""),
        (SyntaxKind::KT_LAMBDA_EXPR, "{ side() }"),
        (SyntaxKind::KT_ANONYMOUS_FUN_EXPR, "fun() { side() }"),
        (SyntaxKind::KT_CALLABLE_REF, "String::length"),
        (SyntaxKind::KT_CALLABLE_REF, "::top"),
        (SyntaxKind::KT_CALLABLE_REF, "box::v"),
        (SyntaxKind::KT_LABELED_EXPR, "l@1"),
        (SyntaxKind::KT_ANNOTATED_EXPR, "@Suppress(\"UNUSED\") 2"),
        (SyntaxKind::KT_IF_EXPR, "if (c) a else b"),
        (SyntaxKind::KT_DOT_EXPR, "box.v"),
        (SyntaxKind::KT_BINARY_EXPR, "(o === s) && (o !== null)"),
        (SyntaxKind::KT_BINARY_EXPR, "(a == b) && (o == null)"),
        (SyntaxKind::KT_BINARY_EXPR, "a + b * 2 - a / 3"),
        (
            SyntaxKind::KT_STRING_TEMPLATE_EXPR,
            "\"plain $imm ${a + 1}\"",
        ),
        (SyntaxKind::KT_NAME_EXPR, "imm"),
        (SyntaxKind::KT_NAME_EXPR, "local"),
    ];
    for (kind, text) in pure {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(
            !fx.matter() && fx.is_steady(),
            "expected pure/steady for `{text}`, got {fx:?}"
        );
    }
}

#[test]
fn kotlin_property_and_escaped_local_effects() {
    let source = "\
interface I { val ifaceVal: Int }
open class A : I {
    val plainVal: Int = 1
    var plainVar: Int = 2
    lateinit var lateVar: String
    val withGetter: Int get() = 3
    open val openVal: Int = 4
    override val ifaceVal: Int = 5
    fun g() {
        var escaped = 1
        val writer = { escaped = 2 }
        val r1 = plainVal
        val r2 = plainVar
        val r3 = lateVar
        val r4 = withGetter
        val r5 = openVal
        val r6 = ifaceVal
        val r7 = escaped
    }
}";
    let writer = workspace("A.kt", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let r1 = ev.of(&find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "plainVal"));
    assert_eq!(r1, Effects::NONE);

    let r2 = ev.of(&find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "plainVar"));
    assert!(!r2.matter());
    assert!(!r2.is_steady());
    assert!(r2.order_matters(Effects::RUN));

    let r3 = ev.of(&find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "lateVar"));
    assert!(r3.matter());
    assert!(!r3.is_steady());
    assert!(r3.order_matters(Effects::RUN));

    for name in ["withGetter", "openVal", "ifaceVal"] {
        let fx = ev.of(&find_node_text(&root, SyntaxKind::KT_NAME_EXPR, name));
        assert!(
            fx.order_matters(Effects::THROW),
            "expected RUN for `{name}`, got {fx:?}"
        );
    }

    let r7 = ev.of(&find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "escaped"));
    assert!(!r7.matter());
    assert!(!r7.is_steady());
    assert!(r7.order_matters(Effects::RUN));
}

#[test]
fn kotlin_throwing_and_running_expressions() {
    let source = "\
class Custom {
    operator fun plus(other: Custom): Custom = this
    operator fun unaryMinus(): Custom = this
    val prop: Int get() = 1
}
class A {
    fun g(a: Int, b: Int, c: Boolean, s: String?, custom: Custom, arr: IntArray) {
        var v = 1
        val e1 = s!!
        val e2 = (s as String)
        val e3 = a / b
        val e4 = a % 0
        val e5 = custom == Custom()
        val e6 = custom + custom
        val e7 = -custom
        val e8 = \"$custom\"
        val e9 = \"${custom}\"
        val e10 = if (c) { 1 } else { 2 }
        val e11 = when (a) { 1 -> 2 else -> 3 }
        val e12 = 1..a
        val e13 = arr[0]
        val e14 = v++
        val e15 = custom?.prop
    }
}";
    let writer = workspace("A.kt", source);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    let throwing = [
        (SyntaxKind::KT_POSTFIX_EXPR, "s!!"),
        (SyntaxKind::KT_AS_EXPR, "s as String"),
        (SyntaxKind::KT_BINARY_EXPR, "a / b"),
        (SyntaxKind::KT_BINARY_EXPR, "a % 0"),
    ];
    for (kind, text) in throwing {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(fx.matter(), "expected THROW for `{text}`, got {fx:?}");
        assert!(
            !fx.order_matters(Effects::THROW),
            "expected THROW (not RUN) for `{text}`, got {fx:?}"
        );
    }

    let running = [
        (SyntaxKind::KT_BINARY_EXPR, "custom == Custom()"),
        (SyntaxKind::KT_BINARY_EXPR, "custom + custom"),
        (SyntaxKind::KT_UNARY_EXPR, "-custom"),
        (SyntaxKind::KT_STRING_TEMPLATE_EXPR, "\"$custom\""),
        (SyntaxKind::KT_STRING_TEMPLATE_EXPR, "\"${custom}\""),
        (SyntaxKind::KT_IF_EXPR, "if (c) { 1 } else { 2 }"),
        (SyntaxKind::KT_WHEN_EXPR, "when (a) { 1 -> 2 else -> 3 }"),
        (SyntaxKind::KT_RANGE_EXPR, "1..a"),
        (SyntaxKind::KT_INDEX_EXPR, "arr[0]"),
        (SyntaxKind::KT_SAFE_ACCESS_EXPR, "custom?.prop"),
    ];
    for (kind, text) in running {
        let fx = ev.of(&find_node_text(&root, kind, text));
        assert!(
            fx.order_matters(Effects::THROW),
            "expected RUN for `{text}`, got {fx:?}"
        );
    }

    let inc = ev.of(&find_node_text(&root, SyntaxKind::KT_POSTFIX_EXPR, "v++"));
    assert!(inc.matter());
    assert!(!inc.is_steady());
}

#[test]
fn kotlin_safe_access_with_plain_property_is_pure() {
    let source = "\
class Box(val v: Int)
fun g(box: Box?): Int? = box?.v";
    let fx = eval_expr("A.kt", source, SyntaxKind::KT_SAFE_ACCESS_EXPR, "box?.v");
    assert!(!fx.matter());
    assert!(fx.is_steady());
}

#[test]
fn of_callee_java_and_kotlin_variants() {
    let java = "\
class A {
    <T> A f(int x) { return this; }
    A make() { return this; }
    void g(A a) {
        f(1);
        a.f(2);
        make().f(3);
        a.<String>f(4);
        make().<String>f(5);
    }
}";
    let writer = workspace("A.java", java);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    assert_eq!(
        ev.of_callee(&call_syntax_nth(db, file, "f(1)", 0).callee),
        Effects::NONE
    );
    let c1 = ev.of_callee(&call_syntax_nth(db, file, "f(2)", 0).callee);
    assert!(!c1.matter() && c1.is_steady());
    assert!(
        ev.of_callee(&call_syntax_nth(db, file, "f(3)", 0).callee)
            .order_matters(Effects::RUN)
    );
    assert!(
        !ev.of_callee(&call_syntax_nth(db, file, "f(4)", 0).callee)
            .matter()
    );
    assert!(
        ev.of_callee(&call_syntax_nth(db, file, "f(5)", 0).callee)
            .order_matters(Effects::RUN)
    );

    let kt = "\
class Box(val x: Int)
fun <T> f(x: Int) {}
fun make(): Box = Box(1)
fun g(fn: (Int) -> Unit) { f<Int>(1); Box(2); fn(3); make().toString() }";
    let kt_writer = workspace("A.kt", kt);
    let kt_db = kt_writer.test_db().db();
    let kt_file = kt_writer.source_file(0);
    let kt_root = full_cst(kt_db, kt_file).cst();
    let kt_ev = evaluation(kt_db, kt_file, &kt_root);

    assert_eq!(
        kt_ev.of_callee(&call_syntax_nth(kt_db, kt_file, "f<Int>(1)", 0).callee),
        Effects::NONE
    );
    assert_eq!(
        kt_ev.of_callee(&call_syntax_nth(kt_db, kt_file, "Box(2)", 0).callee),
        Effects::NONE
    );
    assert!(
        !kt_ev
            .of_callee(&call_syntax_nth(kt_db, kt_file, "fn(3)", 0).callee)
            .matter()
    );
    assert!(
        kt_ev
            .of_callee(&call_syntax_nth(kt_db, kt_file, "toString()", 0).callee)
            .order_matters(Effects::RUN)
    );
}

#[test]
fn of_callee_kotlin_script_top_level_function_is_none() {
    let writer = workspace("script.kts", "fun helper(x: Int) {}\nhelper(1)");
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);
    assert_eq!(
        ev.of_callee(&call_syntax_nth(db, file, "helper(1)", 0).callee),
        Effects::NONE
    );
}

#[test]
fn relies_on_kotlin_smart_cast_and_java_false() {
    let writer = workspace(
        "A.kt",
        "fun take(a: Any, b: Int) {}\nfun g(x: String?, y: String?) { val z = y; take(x!!, x.length) }",
    );
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);
    let first = find_node_text(&root, SyntaxKind::KT_POSTFIX_EXPR, "x!!");
    let second = find_node_text(&root, SyntaxKind::KT_DOT_EXPR, "x.length");
    let unrelated = find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "y");
    assert!(ev.relies_on(&second, Effects::THROW, tokens(&first)));
    assert!(ev.relies_on(&second, Effects::RUN, tokens(&first)));
    assert!(!ev.relies_on(&second, Effects::NONE, tokens(&first)));
    assert!(!ev.relies_on(&second, Effects::THROW, tokens(&unrelated)));

    let jw = workspace(
        "A.java",
        "class A { void take(Object a, int b) {} void g(String x) { take(x, x.length()); } }",
    );
    let jdb = jw.test_db().db();
    let jf = jw.source_file(0);
    let jr = full_cst(jdb, jf).cst();
    let jev = evaluation(jdb, jf, &jr);
    let j1 = find_node_text(&jr, SyntaxKind::NAME_EXPR, "x");
    let j2 = find_node_text(&jr, SyntaxKind::CALL_EXPR, "x.length()");
    assert!(!jev.relies_on(&j2, Effects::RUN, tokens(&j1)));
}

#[test]
fn receiver_class_resolves_instance_static_type_arg_and_safe_receivers() {
    let java = "class Box { static void stat() {} <T> void inst() {} void g(Box b) { stat(); Box.stat(); b.inst(); b.<String>inst(); } }";
    let writer = workspace("Box.java", java);
    let (db, file) = (writer.test_db().db(), writer.source_file(0));
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);

    assert!(receiver_class(db, &ev, &call_syntax_nth(db, file, "stat()", 1).callee).is_none());
    let static_cls = receiver_class(db, &ev, &call_syntax_nth(db, file, "stat()", 2).callee);
    let inst_cls = receiver_class(db, &ev, &call_syntax_nth(db, file, "inst()", 1).callee);
    let type_arg_cls = receiver_class(db, &ev, &call_syntax_nth(db, file, "inst()", 2).callee);
    assert!(static_cls.is_some());
    assert_eq!(static_cls, inst_cls);
    assert_eq!(inst_cls, type_arg_cls);

    let kt_writer = workspace(
        "Box.kt",
        "class Box { fun m() {} }\nfun g(b: Box?) { b?.m() }",
    );
    let (kt_db, kt_file) = (kt_writer.test_db().db(), kt_writer.source_file(0));
    let kt_root = full_cst(kt_db, kt_file).cst();
    let kt_ev = evaluation(kt_db, kt_file, &kt_root);
    assert!(
        receiver_class(
            kt_db,
            &kt_ev,
            &call_syntax_nth(kt_db, kt_file, "m()", 1).callee
        )
        .is_some()
    );
}

#[test]
fn results_tokens_strip_parens_and_is_primitive_helpers() {
    let kt = "\
fun g(c: Boolean, x: Int?, s: String): Int {
    val a = ((if (c) 1 else (x ?: 2)))
    val b = when (c) { true -> { 3 } false -> 4 }
    val d = try { 5 } catch (e: Exception) { 6 }
    val e = l@7
    val f = s
    return a + b + d + e
}";
    let writer = workspace("A.kt", kt);
    let (db, file) = (writer.test_db().db(), writer.source_file(0));
    let root = full_cst(db, file).cst();
    let ev = evaluation(db, file, &root);
    let texts = |n: &vlie_parse_queries::SyntaxNode| -> Vec<String> {
        results(n)
            .into_iter()
            .map(|r| r.text().to_string().trim().to_owned())
            .collect()
    };

    let paren = find_node_text(
        &root,
        SyntaxKind::KT_PAREN_EXPR,
        "((if (c) 1 else (x ?: 2)))",
    );
    assert_eq!(strip_parens(paren.clone()).kind(), SyntaxKind::KT_IF_EXPR);
    let res_a = texts(&paren);
    assert!(["1", "x", "2"].iter().all(|s| res_a.iter().any(|r| r == s)));

    let res_b = texts(&find_node_containing(
        &root,
        SyntaxKind::KT_WHEN_EXPR,
        "when (c)",
    ));
    assert!(["3", "4"].iter().all(|s| res_b.iter().any(|r| r == s)));

    let res_d = texts(&find_node_containing(
        &root,
        SyntaxKind::KT_TRY_EXPR,
        "try { 5 }",
    ));
    assert!(["5", "6"].iter().all(|s| res_d.iter().any(|r| r == s)));

    let labeled = find_node_text(&root, SyntaxKind::KT_LABELED_EXPR, "l@7");
    assert_eq!(texts(&labeled), vec!["7"]);
    assert_eq!(
        tokens(&labeled)
            .filter(|t| !t.kind().is_trivia())
            .map(|t| t.text().to_owned())
            .collect::<Vec<_>>(),
        vec!["l", "@", "7"]
    );
    assert!(ev.is_primitive(&find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "a")));
    assert!(!ev.is_primitive(&find_node_text(&root, SyntaxKind::KT_NAME_EXPR, "s")));
}

#[test]
fn move_parameter_java_evaluation_order_rules() {
    check(
        "A.java",
        "class A {\n    void f(int a, int b) {}\n    void g(int x) { f(x, 1); }\n}",
        "int a",
        RIGHT,
        "class A {\n    void f(int b, int a) {}\n    void g(int x) { f(1, x); }\n}",
    );
    // Local read vs RUN can swap because RUN cannot mutate a Java local.
    check(
        "A.java",
        "class A {\n    int side() { return 1; }\n    void f(int a, int b) {}\n    void g(int x) { f(x, side()); }\n}",
        "int a",
        RIGHT,
        "class A {\n    int side() { return 1; }\n    void f(int b, int a) {}\n    void g(int x) { f(side(), x); }\n}",
    );
    // RUN vs RUN, SHARED_READ vs RUN, LOCAL_WRITE vs LOCAL_READ, THROW (unboxing) vs RUN.
    let conflicting = [
        "class A {\n    int a() { return 1; }\n    int b() { return 2; }\n    void f(int x, int y) {}\n    void g() { f(a(), b()); }\n}",
        "class A {\n    int field;\n    int side() { return 1; }\n    void f(int x, int y) {}\n    void g() { f(this.field, side()); }\n}",
        "class A {\n    void f(int x, int y) {}\n    void g(int v) { f(v++, v); }\n}",
        "class A {\n    int side() { return 1; }\n    void f(int x, int y) {}\n    void g(Integer v) { f(v, side()); }\n}",
    ];
    for source in conflicting {
        refused("A.java", source, "int x", RIGHT, &Refusal::EvaluationOrder);
    }
}

#[test]
fn move_parameter_kotlin_preserves_order_with_named_arguments() {
    check(
        "A.kt",
        "fun a(): Int = 1\nfun b(): Int = 2\nfun f(x: Int, y: Int) {}\nfun g() { f(a(), b()) }",
        "x: Int",
        RIGHT,
        "fun a(): Int = 1\nfun b(): Int = 2\nfun f(y: Int, x: Int) {}\nfun g() { f(x = a(), y = b()) }",
    );
    // Smart-cast dependency (`x!!` before `x.length`) keeps order by naming arguments.
    check(
        "A.kt",
        "fun f(a: Any, b: Int) {}\nfun g(x: String?) { f(x!!, x.length) }",
        "a: Any",
        RIGHT,
        "fun f(b: Int, a: Any) {}\nfun g(x: String?) { f(a = x!!, b = x.length) }",
    );
    check(
        "A.kt",
        "fun f(x: Int, y: Int) {}\nfun g(a: Int) { f(a, 1) }",
        "x: Int",
        RIGHT,
        "fun f(y: Int, x: Int) {}\nfun g(a: Int) { f(1, a) }",
    );
}
