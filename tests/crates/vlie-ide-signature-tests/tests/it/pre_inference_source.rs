// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for `source.rs` (pre-inference `OpenFilesParsed` and
//! `FullyParsed` signature help): `this.f(...)` isolation, companion object
//! and backtick-escaped receivers, Kotlin constructors and enclosing classes,
//! nested generic type arguments, unsupported receiver rejections (`::`,
//! `super`, call/index chains), cross-package named/star/alias imports,
//! unimported package isolation, and cross-language vararg calls.

use vlie_core::Language::{Java, Kotlin};
use vlie_salsa::AvailabilityLevel::{FullyParsed, OpenFilesParsed};

use crate::common::{active_summary, ordered_labels, single_help, sorted_labels, workspace_help};

#[test]
fn this_call_matches_only_innermost_class_in_java_and_kotlin() {
    let java = "\
class Outer {
    void ping(String s) {}
    class Inner {
        void ping(int n) {}
        void f() { this.ping(|); }
    }
}
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Java, java).expect("Java this.ping()");
        assert_eq!(
            ordered_labels(&help),
            vec!["ping(int n)"],
            "{level:?}: this.ping() must not include outer class method"
        );
    }

    let java_missing = "\
class Outer {
    void onlyOuter(String s) {}
    class Inner {
        void f() { this.onlyOuter(|); }
    }
}
";
    for level in [OpenFilesParsed, FullyParsed] {
        assert_eq!(
            single_help(level, Java, java_missing),
            None,
            "{level:?}: this.onlyOuter() must not match outer class"
        );
    }

    let kotlin = "\
fun ping(b: Boolean) {}
class Outer {
    fun ping(s: String) {}
    inner class Inner {
        fun ping(n: Int) {}
        fun f() { this.ping(|) }
    }
}
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Kotlin, kotlin).expect("Kotlin this.ping()");
        assert_eq!(
            ordered_labels(&help),
            vec!["ping(n: Int)"],
            "{level:?}: this.ping() must match only Inner"
        );
    }
}

#[test]
fn this_call_never_searches_other_files_at_fully_parsed() {
    let other = "\
package p
class A {
    fun helper(x: Int) {}
}
";
    let caller = "\
package p
class B {
    fun f() { this.helper(|) }
}
";
    let help = workspace_help(
        FullyParsed,
        &[("src/p/A.kt", other, Kotlin)],
        "src/p/B.kt",
        caller,
        Kotlin,
    );
    assert_eq!(help, None, "this.helper() must never match another file");
}

#[test]
fn companion_object_methods_are_found_before_inference() {
    let same_file = "\
class Lib {
    companion object {
        fun build(a: Int) {}
        fun build(a: Int, b: String) {}
    }
}
fun f() { Lib.build(1, |\"x\") }
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Kotlin, same_file).expect("same-file companion");
        assert_eq!(
            sorted_labels(&help),
            vec!["build(a: Int)", "build(a: Int, b: String)"],
            "{level:?}"
        );
        assert_eq!(
            active_summary(&help),
            ("build(a: Int, b: String)", Some(1)),
            "{level:?}"
        );
    }

    let named_companion = "\
class Lib {
    companion object Factory {
        fun create(name: String) {}
    }
}
fun f() { Lib.create(|\"a\") }
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Kotlin, named_companion).expect("named companion");
        assert_eq!(
            active_summary(&help),
            ("create(name: String)", Some(0)),
            "{level:?}"
        );
    }
}

#[test]
fn backtick_escaped_receiver_and_method_name_work_before_inference() {
    let source = "\
class Lib {
    companion object {
        fun `send msg`(code: Int, body: String) {}
    }
}
fun f() { `Lib`.`send msg`(200, |\"ok\") }
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Kotlin, source).expect("backtick receiver and method");
        assert_eq!(
            active_summary(&help),
            ("`send msg`(code: Int, body: String)", Some(1)),
            "{level:?}"
        );
    }

    let other = "\
package p
class Lib {
    companion object {
        fun ping(n: Int) {}
    }
}
";
    let caller = "\
package q
import p.Lib
fun f() { `Lib`.ping(|1) }
";
    let cross = workspace_help(
        FullyParsed,
        &[("src/p/Lib.kt", other, Kotlin)],
        "src/q/Caller.kt",
        caller,
        Kotlin,
    )
    .expect("cross-file backtick receiver");
    assert_eq!(active_summary(&cross), ("ping(n: Int)", Some(0)));
}

#[test]
fn kotlin_constructor_and_enclosing_class_method_work_before_inference() {
    let ctor_src = "\
class Box(val a: Int) {
    constructor(a: Int, b: String) : this(a)
}
fun f() { Box(1, |\"x\") }
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Kotlin, ctor_src).expect("Kotlin ctor before inference");
        assert_eq!(
            sorted_labels(&help),
            vec!["Box(a: Int)", "Box(a: Int, b: String)"],
            "{level:?}"
        );
        assert_eq!(
            active_summary(&help),
            ("Box(a: Int, b: String)", Some(1)),
            "{level:?}"
        );
    }

    let nested_kotlin = "\
class Outer {
    fun outerWork(x: Int, y: String) {}
    inner class Inner {
        fun f() { outerWork(1, |\"a\") }
    }
}
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Kotlin, nested_kotlin).expect("Kotlin nested enclosing");
        assert_eq!(
            active_summary(&help),
            ("outerWork(x: Int, y: String)", Some(1)),
            "{level:?}"
        );
    }

    let nested_java = "\
class Outer {
    void outerWork(int x, String y) {}
    class Inner {
        void f() { outerWork(1, |\"a\"); }
    }
}
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Java, nested_java).expect("Java nested enclosing");
        assert_eq!(
            active_summary(&help),
            ("outerWork(int x, String y)", Some(1)),
            "{level:?}"
        );
    }
}

#[test]
fn nested_generic_type_arguments_are_skipped_before_inference() {
    let java = "\
class List<E> {}
class Box<T> {
    Box(T item, int count) {}
}
class Use {
    void f() { new Box<List<String>>(null, |1); }
}
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Java, java).expect("Java new Box<List<String>>");
        assert_eq!(
            active_summary(&help),
            ("Box(T item, int count)", Some(1)),
            "{level:?}"
        );
    }

    let kotlin = "\
class List<E>
fun <T> wrap(item: T, count: Int) {}
fun f() { wrap<List<Int>>(null, |1) }
";
    for level in [OpenFilesParsed, FullyParsed] {
        let help = single_help(level, Kotlin, kotlin).expect("Kotlin wrap<List<Int>>");
        assert_eq!(
            active_summary(&help),
            ("wrap(item: T, count: Int)", Some(1)),
            "{level:?}"
        );
    }
}

#[test]
fn unsupported_receivers_return_none_before_inference() {
    let kotlin_decl = "\
open class Base { open fun f(x: Int) {} }
class Sub : Base() {
    fun a(): Sub = this
    fun f(x: Int) {}
    fun u(xs: Array<Sub>) {
        ";
    let kotlin_cases = ["::f(|)", "super.f(|)", "a().f(|)", "xs[0].f(|)"];
    for level in [OpenFilesParsed, FullyParsed] {
        for call in kotlin_cases {
            let source = format!("{kotlin_decl}{call}\n    }}\n}}");
            assert_eq!(
                single_help(level, Kotlin, &source),
                None,
                "Kotlin {level:?} {call} must return None before inference"
            );
        }
    }

    let java_decl = "\
class Base { void f(int x) {} }
class Sub extends Base {
    Sub a() { return this; }
    void f(int x) {}
    void u(Sub[] xs) {
        ";
    let java_cases = ["super.f(|);", "a().f(|);", "xs[0].f(|);"];
    for level in [OpenFilesParsed, FullyParsed] {
        for call in java_cases {
            let source = format!("{java_decl}{call}\n    }}\n}}");
            assert_eq!(
                single_help(level, Java, &source),
                None,
                "Java {level:?} {call} must return None before inference"
            );
        }
    }
}

#[test]
fn cross_package_named_star_and_alias_imports_work_at_fully_parsed() {
    let lib = "\
package p
fun foo(a: Int, b: String) {}
class Lib {
    companion object {
        fun emit(code: Int) {}
    }
}
class Box(val item: Int, val label: String)
";
    let named = "\
package q
import p.foo
fun u() { foo(1, |\"a\") }
";
    let named_help = workspace_help(
        FullyParsed,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/Named.kt",
        named,
        Kotlin,
    )
    .expect("named import at FullyParsed");
    assert_eq!(
        active_summary(&named_help),
        ("foo(a: Int, b: String)", Some(1))
    );

    // Same-file import alias at OpenFilesParsed and FullyParsed.
    let same_file_alias = "\
package q
import q.localFn as aliasedFn
fun localFn(x: Int, y: Boolean) {}
fun u() { aliasedFn(1, |true) }
";
    for level in [OpenFilesParsed, FullyParsed] {
        let alias_help = single_help(level, Kotlin, same_file_alias)
            .expect("same-file import alias at pre-inference level");
        assert_eq!(
            active_summary(&alias_help),
            ("localFn(x: Int, y: Boolean)", Some(1)),
            "{level:?}"
        );
    }

    // OpenFilesParsed must NOT search other files.
    assert_eq!(
        workspace_help(
            OpenFilesParsed,
            &[("src/p/Lib.kt", lib, Kotlin)],
            "src/q/Named.kt",
            named,
            Kotlin,
        ),
        None,
        "OpenFilesParsed must not read other files"
    );

    let star = "\
package q
import p.*
fun u() { foo(1, |\"a\") }
";
    let star_help = workspace_help(
        FullyParsed,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/Star.kt",
        star,
        Kotlin,
    )
    .expect("star import at FullyParsed");
    assert_eq!(
        active_summary(&star_help),
        ("foo(a: Int, b: String)", Some(1))
    );

    // Kotlin import alias for top-level function.
    let fn_alias = "\
package q
import p.foo as bar
fun u() { bar(|1, \"a\") }
";
    let fn_alias_help = workspace_help(
        FullyParsed,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/FnAlias.kt",
        fn_alias,
        Kotlin,
    )
    .expect("aliased function at FullyParsed");
    assert_eq!(
        active_summary(&fn_alias_help),
        ("foo(a: Int, b: String)", Some(0))
    );

    // Kotlin import alias for class companion call.
    let member_alias = "\
package q
import p.Lib as L
fun u() { L.emit(|42) }
";
    let member_alias_help = workspace_help(
        FullyParsed,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/MemberAlias.kt",
        member_alias,
        Kotlin,
    )
    .expect("aliased class member at FullyParsed");
    assert_eq!(
        active_summary(&member_alias_help),
        ("emit(code: Int)", Some(0))
    );

    // Kotlin import alias for constructor call.
    let ctor_alias = "\
package q
import p.Box as Holder
fun u() { Holder(1, |\"k\") }
";
    let ctor_alias_help = workspace_help(
        FullyParsed,
        &[("src/p/Lib.kt", lib, Kotlin)],
        "src/q/CtorAlias.kt",
        ctor_alias,
        Kotlin,
    )
    .expect("aliased constructor at FullyParsed");
    assert_eq!(
        active_summary(&ctor_alias_help),
        ("Box(item: Int, label: String)", Some(1))
    );
}

#[test]
fn unimported_package_declarations_return_none_at_fully_parsed() {
    let lib = "\
package secret
fun secretFn(x: Int) {}
class SecretBox(val x: Int)
";
    let caller_fn = "\
package other
fun u() { secretFn(|1) }
";
    assert_eq!(
        workspace_help(
            FullyParsed,
            &[("src/secret/Lib.kt", lib, Kotlin)],
            "src/other/Use.kt",
            caller_fn,
            Kotlin,
        ),
        None
    );

    let caller_ctor = "\
package other
fun u() { SecretBox(|1) }
";
    assert_eq!(
        workspace_help(
            FullyParsed,
            &[("src/secret/Lib.kt", lib, Kotlin)],
            "src/other/Use.kt",
            caller_ctor,
            Kotlin,
        ),
        None
    );
}

#[test]
fn cross_language_vararg_calls_work_before_inference() {
    let java_lib = "\
package p;
public class Logger {
    public static void log(String tag, int... codes) {}
}
";
    let kotlin_caller = "\
package q
import p.Logger
fun u() { Logger.log(\"app\", 1, |2) }
";
    let kt_help = workspace_help(
        FullyParsed,
        &[("src/p/Logger.java", java_lib, Java)],
        "src/q/Use.kt",
        kotlin_caller,
        Kotlin,
    )
    .expect("Kotlin calling Java vararg at FullyParsed");
    assert!(kt_help.signatures[0].variadic, "{kt_help:?}");
    let (kt_label, kt_active) = active_summary(&kt_help);
    assert_eq!(kt_active, Some(1), "label: {kt_label}");
    assert!(
        kt_label.contains("vararg codes: Int"),
        "expected Kotlin vararg rendering for Java int..., got: {kt_label}"
    );

    let kotlin_lib = "\
package p
class Emitter {
    companion object {
        fun emit(head: String, vararg values: Int) {}
    }
}
";
    let java_caller = "\
package q;
import p.Emitter;
class Use {
    void u() { Emitter.emit(\"h\", 1, |2); }
}
";
    let java_help = workspace_help(
        FullyParsed,
        &[("src/p/Emitter.kt", kotlin_lib, Kotlin)],
        "src/q/Use.java",
        java_caller,
        Java,
    )
    .expect("Java calling Kotlin vararg at FullyParsed");
    assert!(java_help.signatures[0].variadic, "{java_help:?}");
    let (java_label, java_active) = active_summary(&java_help);
    assert_eq!(java_active, Some(1), "label: {java_label}");
    assert!(
        java_label.contains("... values"),
        "expected Java variadic rendering for Kotlin vararg, got: {java_label}"
    );
}
