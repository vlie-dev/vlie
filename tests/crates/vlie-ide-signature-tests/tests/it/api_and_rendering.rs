// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `vlie-ide-signature` root API (`lib.rs`): `argument_type_ref`,
//! `default_constructor`, `lambda_for` branches, leading-whitespace access
//! boundary, `chosen` index offset across local/invoke/top-level overloads,
//! `AvailabilityLevel::Lexical`, and cross-language `render_full`.

use vlie_core::Language::{Java, Kotlin};
use vlie_ide_signature::{Call, argument_type_ref, signature_help};
use vlie_item_tree::{PrimitiveType, TypeRef};
use vlie_salsa::AvailabilityLevel::{FullSemantic, Lexical};

use crate::common::{
    active_summary, ordered_labels, resolve_at, semantic_file, single_help, sorted_labels,
    workspace_help,
};

fn describe_type_ref(ty: &TypeRef) -> String {
    match ty.unannotated() {
        TypeRef::Primitive(p) => match p {
            PrimitiveType::Boolean => "boolean".to_owned(),
            PrimitiveType::Byte => "byte".to_owned(),
            PrimitiveType::Short => "short".to_owned(),
            PrimitiveType::Int => "int".to_owned(),
            PrimitiveType::Long => "long".to_owned(),
            PrimitiveType::Char => "char".to_owned(),
            PrimitiveType::Float => "float".to_owned(),
            PrimitiveType::Double => "double".to_owned(),
            PrimitiveType::Void => "void".to_owned(),
        },
        TypeRef::Named { name, .. } => name.as_str().to_owned(),
        TypeRef::Array { element, .. } => format!("{}[]", describe_type_ref(element)),
        other => format!("{other:?}"),
    }
}

fn argument_type_name(language: vlie_core::Language, text: &str) -> Option<String> {
    let (db, file, offset) = semantic_file(language, text);
    let (access, list, call) = resolve_at(&db, file, offset)?;
    let Call::Members(member_call) = call else {
        return None;
    };
    let member = member_call
        .resolved
        .or_else(|| member_call.overloads.first().copied())?;
    let ty = argument_type_ref(&access, (member_call.site.0, member), list, offset)?;
    Some(describe_type_ref(&ty))
}

#[test]
fn argument_type_ref_maps_java_positional_parameters() {
    let decl = "class A { void f(int a, String b, long c) {} \
                void u() { ";
    let cases = [
        ("f(|1, \"x\", 2L);", Some("int")),
        ("f(1, |\"x\", 2L);", Some("String")),
        ("f(1, \"x\", |2L);", Some("long")),
        ("f(1, \"x\", 2L, |3);", None),
        ("f(|);", Some("int")),
    ];
    for (call, expected) in cases {
        let source = format!("{decl}{call} }} }}");
        assert_eq!(
            argument_type_name(Java, &source).as_deref(),
            expected,
            "case: {call}"
        );
    }
}

#[test]
fn argument_type_ref_returns_element_type_for_java_vararg() {
    let decl = "class A { void v(String head, int... nums) {} \
                void w(String... items) {} void u() { ";
    let cases = [
        ("v(|\"h\", 1, 2);", Some("String")),
        ("v(\"h\", |1, 2);", Some("int")),
        ("v(\"h\", 1, 2, |3);", Some("int")),
        ("w(|\"a\", \"b\");", Some("String")),
        ("w(\"a\", \"b\", |\"c\");", Some("String")),
    ];
    for (call, expected) in cases {
        let source = format!("{decl}{call} }} }}");
        assert_eq!(
            argument_type_name(Java, &source).as_deref(),
            expected,
            "case: {call}"
        );
    }
}

#[test]
fn argument_type_ref_returns_none_for_zero_param_java_method() {
    let source = "class A { void empty() {} void u() { empty(|); } }";
    assert_eq!(argument_type_name(Java, source), None);
}

#[test]
fn argument_type_ref_distinguishes_nested_java_calls() {
    let decl = "class A { int inner(boolean flag, long count) { return 0; } \
                void outer(int x, String label) {} void u() { ";
    let inner_first = format!("{decl}outer(inner(|true, 1L), \"a\"); }} }}");
    let inner_second = format!("{decl}outer(inner(true, |1L), \"a\"); }} }}");
    let outer_second = format!("{decl}outer(inner(true, 1L), |\"a\"); }} }}");
    assert_eq!(
        argument_type_name(Java, &inner_first).as_deref(),
        Some("boolean")
    );
    assert_eq!(
        argument_type_name(Java, &inner_second).as_deref(),
        Some("long")
    );
    assert_eq!(
        argument_type_name(Java, &outer_second).as_deref(),
        Some("String")
    );
}

#[test]
fn argument_type_ref_maps_kotlin_positional_and_named_parameters() {
    let decl = "fun f(a: Int, b: String, c: Long = 0L) {}\nfun u() { ";
    let cases = [
        ("f(|1, \"x\", 2L)", Some("Int")),
        ("f(1, |\"x\", 2L)", Some("String")),
        ("f(1, \"x\", |2L)", Some("Long")),
        ("f(b = |\"x\", a = 1)", Some("String")),
        ("f(c = |2L, a = 1, b = \"x\")", Some("Long")),
        ("f(1, \"x\", 2L, |3)", None),
        ("f(missing = |1)", None),
    ];
    for (call, expected) in cases {
        let source = format!("{decl}{call} }}");
        assert_eq!(
            argument_type_name(Kotlin, &source).as_deref(),
            expected,
            "case: {call}"
        );
    }
}

#[test]
fn argument_type_ref_handles_kotlin_vararg_positional_and_named() {
    let decl = "fun v(head: String, vararg nums: Int) {}\n\
                fun mid(vararg nums: Int, tail: String) {}\nfun u() { ";
    let cases = [
        ("v(|\"h\", 1, 2)", Some("String")),
        ("v(\"h\", |1, 2)", Some("Int")),
        ("v(\"h\", 1, 2, |3)", Some("Int")),
        // Named vararg passes an array, not a single element.
        ("v(\"h\", nums = |intArrayOf(1))", None),
        ("mid(|1, 2, tail = \"t\")", Some("Int")),
        ("mid(1, |2, tail = \"t\")", Some("Int")),
        ("mid(1, 2, tail = |\"t\")", Some("String")),
        ("mid(nums = |intArrayOf(1), tail = \"t\")", None),
    ];
    for (call, expected) in cases {
        let source = format!("{decl}{call} }}");
        assert_eq!(
            argument_type_name(Kotlin, &source).as_deref(),
            expected,
            "case: {call}"
        );
    }
}

#[test]
fn argument_type_ref_distinguishes_nested_kotlin_calls() {
    let decl = "fun inner(flag: Boolean, count: Long): Int = 0\n\
                fun outer(x: Int, label: String) {}\nfun u() { ";
    let inner_first = format!("{decl}outer(inner(|true, 1L), \"a\") }}");
    let inner_second = format!("{decl}outer(inner(true, |1L), \"a\") }}");
    let outer_named = format!("{decl}outer(label = |\"a\", x = inner(true, 1L)) }}");
    assert_eq!(
        argument_type_name(Kotlin, &inner_first).as_deref(),
        Some("Boolean")
    );
    assert_eq!(
        argument_type_name(Kotlin, &inner_second).as_deref(),
        Some("Long")
    );
    assert_eq!(
        argument_type_name(Kotlin, &outer_named).as_deref(),
        Some("String")
    );
}

#[test]
fn lexical_availability_returns_no_signature_help() {
    let java = "class A { void f(int a) { f(|1); } }";
    let kotlin = "fun f(a: Int) { f(|1) }";
    assert_eq!(single_help(Lexical, Java, java), None);
    assert_eq!(single_help(Lexical, Kotlin, kotlin), None);
}

#[test]
fn kotlin_default_constructor_shows_empty_signature_and_kdoc() {
    let source = "\
/** A plain holder with no explicit constructor. */
class Plain {
    fun ping(): Int = 1
}
fun f() = Plain(|)
";
    let help = single_help(FullSemantic, Kotlin, source).expect("default constructor help");
    assert_eq!(ordered_labels(&help), vec!["Plain()"]);
    assert_eq!(help.active_signature, 0);
    assert_eq!(help.signatures[0].active_parameter, None);
    let doc = help.signatures[0]
        .documentation
        .as_deref()
        .expect("KDoc on class");
    assert!(
        doc.contains("plain holder"),
        "expected class KDoc on default constructor, got: {doc:?}"
    );
}

#[test]
fn kotlin_default_constructor_without_kdoc_has_no_documentation() {
    let source = "class Bare\nfun f() = Bare(|)";
    let help = single_help(FullSemantic, Kotlin, source).expect("bare default constructor");
    assert_eq!(ordered_labels(&help), vec!["Bare()"]);
    assert_eq!(help.signatures[0].documentation, None);
}

#[test]
fn kotlin_nested_class_default_constructor_preserves_kdoc() {
    let source = "\
class Outer {
    /** Nested documentation. */
    class Inner
}
fun f() = Outer.Inner(|)
";
    let help = single_help(FullSemantic, Kotlin, source).expect("nested default constructor");
    assert_eq!(ordered_labels(&help), vec!["Inner()"]);
    let doc = help.signatures[0]
        .documentation
        .as_deref()
        .expect("nested class KDoc");
    assert!(
        doc.contains("Nested documentation"),
        "expected nested KDoc, got: {doc:?}"
    );
}

#[test]
fn lambda_for_accepts_type_parameter_for_trailing_lambda() {
    let source = "\
fun <T> take(x: T) {}
fun take(x: Int) {}
fun f() { take(|) {} }
";
    let help = single_help(FullSemantic, Kotlin, source).expect("type param lambda");
    assert_eq!(active_summary(&help), ("take(x: () -> Unit)", None));
}

#[test]
fn lambda_for_accepts_kotlin_any_for_trailing_lambda() {
    let source = "\
fun take(x: Int) {}
fun take(x: Any) {}
fun f() { take(|) {} }
";
    let help = single_help(FullSemantic, Kotlin, source).expect("Any lambda");
    assert_eq!(active_summary(&help), ("take(x: Any)", None));
}

#[test]
fn lambda_for_accepts_java_object_for_trailing_lambda() {
    let java = "\
package p;
public class Host {
    public void take(int x) {}
    public void take(Object x) {}
}
";
    let kotlin = "\
import p.Host
fun f(h: Host) { h.take(|) {} }
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Host.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("Java Object lambda");
    let (label, _) = active_summary(&help);
    assert!(
        label.contains("Any"),
        "expected Object/Any overload for trailing lambda, got: {label:?} (all: {:?})",
        ordered_labels(&help)
    );
}

#[test]
fn lambda_for_refuses_array_and_primitive_for_trailing_lambda() {
    let source = "\
fun run(xs: Array<Int>) {}
fun run(n: Int) {}
fun run(block: () -> Unit) {}
fun f() { run(|) {} }
";
    let help = single_help(FullSemantic, Kotlin, source).expect("lambda over array/primitive");
    assert_eq!(active_summary(&help), ("run(block: () -> Unit)", None));
}

#[test]
fn lambda_for_distinguishes_fun_interface_from_plain_interface() {
    let source = "\
interface Plain { fun go() }
fun interface Sam { fun go() }
fun exec(p: Plain) {}
fun exec(s: Sam) {}
fun f() { exec(|) {} }
";
    let help = single_help(FullSemantic, Kotlin, source).expect("SAM vs plain interface");
    assert_eq!(active_summary(&help), ("exec(s: Sam)", None));
}

#[test]
fn lambda_for_prefers_function_type_over_plain_interface() {
    let source = "\
interface Plain { fun go() }
fun exec(a: Int, p: Plain) {}
fun exec(a: Int, block: () -> Unit) {}
fun f() { exec(|1) {} }
";
    let help = single_help(FullSemantic, Kotlin, source).expect("function vs plain interface");
    assert_eq!(
        active_summary(&help),
        ("exec(a: Int, block: () -> Unit)", Some(0))
    );
}

#[test]
fn leading_whitespace_after_closed_class_does_not_leak_private_members_in_java() {
    let source = "\
class Secret {
    private void hide(int a) {}
}

class Caller {
    void f() {
        hide(|);
    }
}
";
    assert_eq!(single_help(FullSemantic, Java, source), None);

    let inside = "\
class Secret {
    private void hide(int a) {}
    void ok() {
        hide(|);
    }
}
";
    let help = single_help(FullSemantic, Java, inside).expect("private method inside own class");
    assert_eq!(active_summary(&help), ("hide(int a)", Some(0)));
}

#[test]
fn leading_whitespace_after_closed_class_does_not_leak_private_members_in_kotlin() {
    let source = "\
class Secret {
    private fun hide(a: Int) {}
}

fun caller() {
    hide(|)
}
";
    assert_eq!(single_help(FullSemantic, Kotlin, source), None);

    let top_val = "\
class Secret {
    private fun hide(a: Int) {}
}
val x = hide(|)
";
    assert_eq!(single_help(FullSemantic, Kotlin, top_val), None);
}

#[test]
fn local_invoke_value_shadowing_top_level_function_keeps_chosen_offset() {
    let source = "\
class Invoker {
    operator fun invoke(a: Int) {}
    operator fun invoke(a: Int, b: String) {}
}
fun action(flag: Boolean) {}
fun caller(action: Invoker) {
    action(1, |\"ok\")
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("invoke shadowing top-level");
    let labels = ordered_labels(&help);
    assert!(
        labels.iter().any(|l| l == "invoke(a: Int, b: String)"),
        "expected invoke overload in {labels:?}"
    );
    assert_eq!(
        active_summary(&help),
        ("invoke(a: Int, b: String)", Some(1))
    );
}

#[test]
fn local_function_and_top_level_function_keep_chosen_offset() {
    let source = "\
fun work(a: Int, b: Int) {}
fun caller() {
    fun work(x: String) {}
    work(|\"hi\")
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("local function shadowing");
    assert_eq!(active_summary(&help), ("work(x: String)", Some(0)));
}

#[test]
fn cross_language_java_calling_kotlin_class_method_and_constructor() {
    let kotlin = "\
package p
class Greeter(val prefix: String, val repeat: Int) {
    fun greet(name: String, loud: Boolean): String = name
    fun join(vararg parts: String): String = \"\"
}
";
    let java_method = "\
import p.Greeter;
class Use {
    void f(Greeter g) {
        g.greet(\"a\", |true);
    }
}
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Greeter.kt", kotlin, Kotlin)],
        "src/Use.java",
        java_method,
        Java,
    )
    .expect("Java calling Kotlin method");
    let (label, active) = active_summary(&help);
    assert_eq!(active, Some(1), "label: {label}");
    assert!(label.contains("greet("), "label: {label}");
    assert!(label.contains("String name"), "label: {label}");
    assert!(label.contains("loud"), "label: {label}");

    let java_ctor = "\
import p.Greeter;
class Use {
    void f() {
        new Greeter(\"hi\", |2);
    }
}
";
    let ctor_help = workspace_help(
        FullSemantic,
        &[("src/p/Greeter.kt", kotlin, Kotlin)],
        "src/Use.java",
        java_ctor,
        Java,
    )
    .expect("Java calling Kotlin constructor");
    let (ctor_label, ctor_active) = active_summary(&ctor_help);
    assert_eq!(ctor_active, Some(1), "label: {ctor_label}");
    assert!(ctor_label.contains("Greeter("), "label: {ctor_label}");
    assert!(ctor_label.contains("String prefix"), "label: {ctor_label}");
    assert!(ctor_label.contains("repeat"), "label: {ctor_label}");

    let java_vararg = "\
import p.Greeter;
class Use {
    void f(Greeter g) {
        g.join(\"a\", |\"b\");
    }
}
";
    let vararg_help = workspace_help(
        FullSemantic,
        &[("src/p/Greeter.kt", kotlin, Kotlin)],
        "src/Use.java",
        java_vararg,
        Java,
    )
    .expect("Java calling Kotlin vararg");
    assert!(vararg_help.signatures[0].variadic, "{vararg_help:?}");
    assert_eq!(vararg_help.signatures[0].active_parameter, Some(0));
}

#[test]
fn cross_language_kotlin_calling_java_method_and_constructor() {
    let java = "\
package p;
public class Box {
    public Box(String label, int size) {}
    public String format(int width, boolean pad) { return \"\"; }
    public static int count(String... items) { return 0; }
}
";
    let kotlin_method = "\
import p.Box
fun f(b: Box) { b.format(10, |true) }
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/Box.java", java, Java)],
        "src/Use.kt",
        kotlin_method,
        Kotlin,
    )
    .expect("Kotlin calling Java method");
    let (label, active) = active_summary(&help);
    assert_eq!(active, Some(1), "label: {label}");
    assert!(label.contains("fun format("), "label: {label}");
    assert!(label.contains("width: Int"), "label: {label}");
    assert!(label.contains("pad: Boolean"), "label: {label}");

    let kotlin_ctor = "\
import p.Box
fun f() { Box(\"k\", |5) }
";
    let ctor_help = workspace_help(
        FullSemantic,
        &[("src/p/Box.java", java, Java)],
        "src/Use.kt",
        kotlin_ctor,
        Kotlin,
    )
    .expect("Kotlin calling Java constructor");
    let (ctor_label, ctor_active) = active_summary(&ctor_help);
    assert_eq!(ctor_active, Some(1), "label: {ctor_label}");
    assert!(ctor_label.contains("Box("), "label: {ctor_label}");
    assert!(ctor_label.contains("size: Int"), "label: {ctor_label}");

    let kotlin_static = "\
import p.Box
fun f() { Box.count(\"a\", |\"b\") }
";
    let static_help = workspace_help(
        FullSemantic,
        &[("src/p/Box.java", java, Java)],
        "src/Use.kt",
        kotlin_static,
        Kotlin,
    )
    .expect("Kotlin calling Java static vararg");
    assert!(static_help.signatures[0].variadic, "{static_help:?}");
    assert_eq!(static_help.signatures[0].active_parameter, Some(0));
}

#[test]
fn signature_help_returns_sorted_overloads_for_mixed_java_and_kotlin_files() {
    let java = "\
package p;
public class MathOps {
    public int add(int a, int b) { return a + b; }
    public long add(long a, long b) { return a + b; }
}
";
    let kotlin = "\
import p.MathOps
fun f(m: MathOps) { m.add(|) }
";
    let help = workspace_help(
        FullSemantic,
        &[("src/p/MathOps.java", java, Java)],
        "src/Use.kt",
        kotlin,
        Kotlin,
    )
    .expect("Java overloads from Kotlin");
    let labels = sorted_labels(&help);
    assert_eq!(labels.len(), 2, "{labels:?}");
    assert!(
        labels.iter().any(|l| l.contains("a: Int, b: Int")),
        "{labels:?}"
    );
    assert!(
        labels.iter().any(|l| l.contains("a: Long, b: Long")),
        "{labels:?}"
    );
}

#[test]
fn signature_help_preserves_parameter_spans_for_each_overload() {
    let source = "fun calc(alpha: Int, beta: String, gamma: Boolean) {}\n\
                  fun f() { calc(1, |\"x\", true) }";
    let help = single_help(FullSemantic, Kotlin, source).expect("signature help");
    let sig = &help.signatures[0];
    assert_eq!(sig.label, "calc(alpha: Int, beta: String, gamma: Boolean)");
    assert_eq!(sig.active_parameter, Some(1));
    assert_eq!(sig.parameters.len(), 3);
    let param = |i: usize| {
        let (start, end) = sig.parameters[i];
        &sig.label[start as usize..end as usize]
    };
    assert_eq!(param(0), "alpha: Int");
    assert_eq!(param(1), "beta: String");
    assert_eq!(param(2), "gamma: Boolean");
    let (db, file, offset) = semantic_file(Kotlin, source);
    let direct = signature_help(db.db(), file, offset).expect("direct call");
    assert_eq!(direct, help);
}
