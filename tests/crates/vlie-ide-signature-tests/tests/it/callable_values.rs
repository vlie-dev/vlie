// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `values.rs`: receiver function types inside and outside
//! implicit receiver scope, explicit `.invoke(...)` on function values,
//! named arguments rejected on function types, trailing lambdas on function
//! values and local functions, context parameters on function types, cyclic
//! `typealias` termination (`MAX_ALIASES = 16`), inferred top-level property
//! function types, and Java fields holding callable values.

use vlie_core::Language::{Java, Kotlin};
use vlie_salsa::AvailabilityLevel::FullSemantic;

use crate::common::{active_summary, ordered_labels, single_help, workspace_help};

#[test]
fn receiver_function_type_omits_receiver_when_supplied_by_implicit_scope() {
    let source = "\
inline fun <T, R> myWith(receiver: T, block: T.() -> R): R = receiver.block()
fun caller(b: Long.(Int) -> Unit) {
    myWith(1L) { b(|2) }
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("receiver fn inside scope");
    assert_eq!(
        active_summary(&help),
        ("b(Int)", Some(0)),
        "complete call inside implicit receiver scope must omit receiver param"
    );

    let outside_scope = "\
fun caller(b: Long.(Int) -> Unit) {
    b(1L, |2)
}
";
    let outside_help =
        single_help(FullSemantic, Kotlin, outside_scope).expect("receiver fn outside scope");
    assert_eq!(
        active_summary(&outside_help),
        ("b(Long, Int)", Some(1)),
        "call outside receiver scope must show receiver as first parameter"
    );
}

#[test]
fn explicit_invoke_on_function_value_shows_receiver_and_is_alone() {
    let source = "\
fun invoke(unrelated: String) {}
fun caller(b: Long.(Int) -> Unit) {
    b.invoke(1L, |2)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("b.invoke(...)");
    assert_eq!(ordered_labels(&help), vec!["invoke(Long, Int)"]);
    assert_eq!(active_summary(&help), ("invoke(Long, Int)", Some(1)));
}

#[test]
fn named_argument_to_function_value_has_no_active_parameter() {
    let source = "\
fun caller(b: (n: Int, label: String) -> Unit) {
    b(n = |1, label = \"x\")
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("named arg on function value");
    assert_eq!(
        active_summary(&help),
        ("b(n: Int, label: String)", None),
        "Kotlin function types do not accept named arguments"
    );

    let positional = "\
fun caller(b: (n: Int, label: String) -> Unit) {
    b(1, |\"x\")
}
";
    let pos_help = single_help(FullSemantic, Kotlin, positional).expect("positional fn value");
    assert_eq!(
        active_summary(&pos_help),
        ("b(n: Int, label: String)", Some(1))
    );
}

#[test]
fn function_value_with_trailing_lambda_assigns_last_parameter_to_lambda() {
    let source = "\
fun caller(b: (count: Int, block: () -> Unit) -> Unit) {
    b(|1) {}
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("fn value with trailing lambda");
    assert_eq!(
        active_summary(&help),
        ("b(count: Int, block: () -> Unit)", Some(0))
    );

    let only_lambda = "\
fun caller(b: (block: () -> Unit) -> Unit) {
    b(|) {}
}
";
    let only_help =
        single_help(FullSemantic, Kotlin, only_lambda).expect("1-param fn value with lambda");
    assert_eq!(
        active_summary(&only_help),
        ("b(block: () -> Unit)", None),
        "trailing lambda owns the sole parameter"
    );
}

#[test]
fn context_parameters_on_function_type_appear_before_value_parameters() {
    let source = "\
class Ctx
fun caller(b: context(Ctx) (n: Int) -> Unit) {
    b(Ctx(), |1)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("context param function type");
    let (label, active) = active_summary(&help);
    assert!(
        label.contains("Ctx") && label.contains("Int"),
        "expected context type Ctx and param Int in {label:?}"
    );
    assert_eq!(active, Some(1), "label: {label}");
}

#[test]
fn cyclic_typealias_terminates_cleanly_at_alias_depth_limit() {
    let mutual_cycle = "\
typealias A = B
typealias B = A
fun caller(fn: A) {
    fn(|1)
}
";
    // Must terminate without infinite recursion or panic.
    let _ = single_help(FullSemantic, Kotlin, mutual_cycle);

    let self_cycle = "\
typealias Loop = Loop
fun caller(fn: Loop) {
    fn(|1)
}
";
    let _ = single_help(FullSemantic, Kotlin, self_cycle);
}

#[test]
fn valid_typealias_chain_preserves_parameter_names_and_type_args() {
    let source = "\
typealias Handler<T> = (item: T, index: Int) -> Unit
typealias StringHandler = Handler<String>
fun caller(h: StringHandler) {
    h(\"a\", |0)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("aliased function type");
    assert_eq!(
        active_summary(&help),
        ("h(item: String, index: Int)", Some(1))
    );
}

#[test]
fn top_level_source_property_with_inferred_function_type_shows_signature() {
    let source = "\
val doubleIt = { x: Int -> x * 2 }
val combine = { a: Int, b: String -> b }
fun caller() {
    doubleIt(|5)
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("inferred top-level lambda val");
    assert_eq!(active_summary(&help), ("doubleIt(Int)", Some(0)));

    let two_arg = "\
val combine = { a: Int, b: String -> b }
fun caller() {
    combine(1, |\"hi\")
}
";
    let help2 = single_help(FullSemantic, Kotlin, two_arg).expect("2-arg inferred lambda val");
    assert_eq!(active_summary(&help2), ("combine(Int, String)", Some(1)));
}

#[test]
fn java_field_holding_callable_object_offers_invoke_overloads_in_kotlin() {
    let kotlin_callable = "\
package p
class Callback {
    operator fun invoke(code: Int) {}
    operator fun invoke(code: Int, message: String) {}
}
";
    let java_holder = "\
package p;
public class Holder {
    public Callback onDone;
}
";
    let kotlin_caller = "\
package q
import p.Holder
fun caller(h: Holder) {
    h.onDone(200, |\"ok\")
}
";
    let help = workspace_help(
        FullSemantic,
        &[
            ("src/p/Callback.kt", kotlin_callable, Kotlin),
            ("src/p/Holder.java", java_holder, Java),
        ],
        "src/q/Caller.kt",
        kotlin_caller,
        Kotlin,
    )
    .expect("Java field with Kotlin operator invoke");
    assert_eq!(
        active_summary(&help),
        ("invoke(code: Int, message: String)", Some(1))
    );
}

#[test]
fn local_function_with_trailing_lambda_and_defaults_maps_parameters() {
    let source = "\
fun outer() {
    fun run(times: Int = 1, action: () -> Unit) {}
    run(|3) {}
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("local fun with trailing lambda");
    assert_eq!(
        active_summary(&help),
        ("run(times: Int, action: () -> Unit)", Some(0))
    );

    let empty_parens = "\
fun outer() {
    fun run(times: Int = 1, action: () -> Unit) {}
    run(|) {}
}
";
    let empty_help =
        single_help(FullSemantic, Kotlin, empty_parens).expect("local fun empty parens + lambda");
    assert_eq!(
        active_summary(&empty_help),
        ("run(times: Int, action: () -> Unit)", Some(0))
    );

    let only_lambda = "\
fun outer() {
    fun run(action: () -> Unit) {}
    run(|) {}
}
";
    let only_help =
        single_help(FullSemantic, Kotlin, only_lambda).expect("local fun sole lambda param");
    assert_eq!(
        active_summary(&only_help),
        ("run(action: () -> Unit)", None)
    );
}

#[test]
fn object_and_companion_operator_invoke_are_listed_on_classifier_call() {
    let object_src = "\
object Runner {
    operator fun invoke(task: String) {}
    operator fun invoke(task: String, retries: Int) {}
}
fun caller() {
    Runner(\"sync\", |3)
}
";
    let obj_help = single_help(FullSemantic, Kotlin, object_src).expect("object invoke");
    assert_eq!(
        active_summary(&obj_help),
        ("invoke(task: String, retries: Int)", Some(1))
    );

    let companion_src = "\
class Factory(val id: Int) {
    companion object {
        operator fun invoke(name: String, count: Int) {}
    }
}
fun caller() {
    Factory(\"item\", |2)
}
";
    let comp_help = single_help(FullSemantic, Kotlin, companion_src).expect("companion invoke");
    assert_eq!(
        active_summary(&comp_help),
        ("invoke(name: String, count: Int)", Some(1))
    );
}

#[test]
fn local_class_property_with_function_type_shows_its_parameters() {
    let source = "\
fun outer() {
    class Local {
        val step: (index: Int, label: String) -> Unit = { _, _ -> }
        fun go() {
            step(0, |\"first\")
        }
    }
}
";
    let help = single_help(FullSemantic, Kotlin, source).expect("local class function property");
    assert_eq!(
        active_summary(&help),
        ("step(index: Int, label: String)", Some(1))
    );
}

#[test]
fn extension_operator_invoke_and_non_operator_invoke_are_distinguished() {
    let ext_invoke = "\
class Tag
operator fun Tag.invoke(code: Int, note: String) {}
fun caller(t: Tag) {
    t(42, |\"ok\")
}
";
    let help = single_help(FullSemantic, Kotlin, ext_invoke).expect("extension operator invoke");
    assert_eq!(
        active_summary(&help),
        ("invoke(code: Int, note: String)", Some(1))
    );

    let non_operator = "\
class Plain {
    fun invoke(code: Int) {}
}
fun caller(p: Plain) {
    p(|1)
}
";
    assert_eq!(
        single_help(FullSemantic, Kotlin, non_operator),
        None,
        "non-operator invoke must not be offered on value call"
    );
}

#[test]
fn captured_function_value_and_parenthesized_nullable_function_type_preserve_names() {
    let captured = "\
fun runBlock(block: () -> Unit) {}
fun outer() {
    val cb: (index: Int, label: String) -> Unit = { _, _ -> }
    runBlock {
        cb(1, |\"cap\")
    }
}
";
    let help = single_help(FullSemantic, Kotlin, captured).expect("captured function value");
    assert_eq!(
        active_summary(&help),
        ("cb(index: Int, label: String)", Some(1))
    );

    let nested_paren = "\
fun caller(fn: (((left: Int, right: String) -> Unit))?) {
    fn?.invoke(1, |\"r\")
}
";
    let paren_help =
        single_help(FullSemantic, Kotlin, nested_paren).expect("parenthesized nullable fn type");
    assert_eq!(
        active_summary(&paren_help),
        ("invoke(left: Int, right: String)", Some(1))
    );
}

#[test]
fn java_field_of_kotlin_function_type_shows_parameters_in_kotlin() {
    let (Some(stdlib), Some(jdk)) = (
        vlie_binary_archives::detect_kotlin_stdlib(),
        vlie_binary_archives::jdk_jar_entry(),
    ) else {
        assert!(std::env::var_os("CI").is_none());
        return;
    };
    let java = "\
package p;
import kotlin.jvm.functions.Function1;
public class Box {
    public Function1<String, Integer> mapper;
}
";
    let (offset, kotlin) =
        crate::common::cursor("package q\nimport p.Box\nfun caller(b: Box) { b.mapper(|\"x\") }\n");
    let mut db = vlie_salsa::TestDb::new();
    let classpath = vlie_salsa::ClasspathInput::new(
        db.db(),
        vec![jdk.clone(), vlie_salsa::JarEntry::new(stdlib, [92; 16])].into(),
    );
    db.db_mut().set_classpath(classpath);
    db.add_file_at("src/p/Box.java", java, Java);
    let file = db.add_file_at("src/q/Use.kt", &kotlin, Kotlin).0;
    db.seal_workspace();
    let help = vlie_ide_signature::signature_help(db.db(), file, offset)
        .expect("Java Function1 field called from Kotlin");
    let (label, active) = active_summary(&help);
    assert_eq!(active, Some(0), "label: {label}");
    assert!(
        label.contains("String"),
        "expected String parameter from Function1<String, Integer>, got: {label}"
    );
}
