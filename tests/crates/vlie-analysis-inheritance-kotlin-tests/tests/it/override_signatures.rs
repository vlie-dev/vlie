// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which members have one signature, and which results fit the overridden
//! one. The verdicts are those of kotlinc 2.5.0 for the same declarations.

use vlie_analysis_inheritance_kotlin::semantic::inheritance::KotlinOverrideRulesCheck as Check;
use vlie_diagnostics::DiagnosticKind::{
    self, KNothingToOverride as Nothing, KOverridePropertyTypeMismatch as PropertyType,
    KOverrideReturnTypeMismatch as ReturnType, KOverridingFinalMember as FinalMember,
    KVarOverriddenByVal as ValOverVar,
};

use crate::case::{Case, kotlin};

/// A class header, and the files that declare its supertype.
struct Header {
    header: &'static str,
    files: fn(Case) -> Case,
}

impl Header {
    fn case(&self, member: &str) -> Case {
        let source = format!("{} {{ {member} }}", self.header);
        (self.files)(kotlin(&source).and_kotlin(COLLECTIONS))
    }

    #[track_caller]
    fn are_clean(&self, members: &[&str]) {
        for member in members {
            self.case(member).is_clean(Check);
        }
    }

    /// Each member is reported with its name, and a final one also with the
    /// class that declares it.
    #[track_caller]
    fn report(&self, kind: DiagnosticKind, members: &[&str]) {
        for member in members {
            let case = self.case(member);
            if kind == FinalMember {
                case.reports(Check, [(kind, &["last", "J"][..])]);
            } else {
                case.reports_marked(Check, kind);
            }
        }
    }
}

const COLLECTIONS: &str = "package kotlin.collections
    interface List<out E>
    interface MutableList<E> : List<E>";

fn plain() -> Header {
    let files = |case: Case| {
        case.and_kotlin(
            "typealias Text = String
             open class B {
                 open fun String.ext() {}
                 open val String.exp: Int get() = 1
                 open fun <T> id(t: T): T = t
                 open fun <T : Number> bounded(t: T) {}
                 open fun v(vararg a: Int) {}
                 open fun w(vararg a: String) {}
                 open fun n(a: String?) {}
                 open fun h(f: (Int) -> Unit) {}
                 open fun sh(f: suspend () -> Unit) {}
                 open fun l(a: List<String>) {}
                 open fun any(): Any? = null
                 open fun cs(): CharSequence = \"\"
                 open fun ls(): List<CharSequence> = listOf()
                 open fun ms(): MutableList<CharSequence> = mutableListOf()
                 open fun fn(): (String) -> Any = { it }
             }",
        )
    };
    let header = "class A : B()";
    Header { header, files }
}

const GENERIC: &str = "open class G<T> {
        open fun take(t: T) {}
        open fun lst(t: List<T>) {}
        open fun give(): T = TODO()
        open var slot: T? = null
    }
    open class H<K> : G<K>()";

fn generic() -> Header {
    let files = |case: Case| case.and_kotlin(GENERIC);
    let header = "class A : G<String>()";
    Header { header, files }
}

fn passed_on() -> Header {
    let files = |case: Case| case.and_kotlin(GENERIC);
    let header = "class A<E> : H<E>()";
    Header { header, files }
}

fn java() -> Header {
    let files = |case: Case| {
        case.and_java(
            "public class J<T> {
                 public String text(String s) { return s; }
                 public java.util.List<String> list() { return null; }
                 public int getSize() { return 1; }
                 public static void shared() {}
                 public int field;
                 public void many(String... s) {}
                 public void boxed(Integer i) {}
                 public void prim(int i) {}
                 public void gen(T t) {}
                 protected void prot() {}
                 public final void last() {}
             }",
        )
        .and_java("package java.lang; public final class String {}")
        .and_java("package java.lang; public final class Integer {}")
        .and_java("package java.lang; public final class Long {}")
        .and_java("package java.util; public interface List<E> {}")
    };
    let header = "class A : J<Long>()";
    Header { header, files }
}

#[test]
fn the_receiver_is_part_of_the_signature() {
    plain().are_clean(&[
        "override fun String.ext() {}",
        "override fun Text.ext() {}",
        "override val String.exp: Int get() = 2",
    ]);
    plain().report(
        Nothing,
        &[
            "override fun Int.«ext»() {}",
            "override fun «ext»() {}",
            "override fun «ext»(s: String) {}",
            "override val Int.«exp»: Int get() = 2",
            "override val «exp»: Int get() = 2",
        ],
    );
}

#[test]
fn type_parameters_are_part_of_the_signature() {
    plain().are_clean(&[
        "override fun <S> id(t: S): S = t",
        "override fun <S> id(t: S): Nothing = TODO()",
        "override fun <S : Number> bounded(t: S) {}",
        "override fun <S> bounded(t: S) where S : Number {}",
    ]);
    plain().report(
        Nothing,
        &[
            "override fun <S : Any> «id»(t: S): S = t",
            "override fun «id»(t: Any?): Any? = t",
            "override fun <S, R> «id»(t: S): S = t",
            "override fun <S : Int> «bounded»(t: S) {}",
            "override fun <S> «bounded»(t: S) {}",
        ],
    );
    plain().report(ReturnType, &["override fun <S> «id»(t: S): Any? = t"]);
}

#[test]
fn a_vararg_is_its_array() {
    plain().are_clean(&[
        "override fun v(vararg a: Int) {}",
        "override fun v(a: IntArray) {}",
        "override fun w(a: Array<out String>) {}",
        "override fun w(vararg a: Text) {}",
    ]);
    plain().report(
        Nothing,
        &[
            "override fun «v»(a: Array<Int>) {}",
            "override fun «v»(vararg a: Int?) {}",
        ],
    );
}

#[test]
fn a_null_mark_is_part_of_the_signature() {
    plain().are_clean(&[
        "override fun n(a: String?) {}",
        "override fun n(a: Text?) {}",
    ]);
    plain().report(Nothing, &["override fun «n»(a: String) {}"]);
}

#[test]
fn a_function_type_is_compared_by_what_it_takes_and_gives() {
    plain().are_clean(&[
        "override fun h(f: Function1<Int, Unit>) {}",
        "override fun h(f: (i: Int) -> Unit) {}",
        "override fun h(f: Int.() -> Unit) {}",
        "override fun sh(f: suspend () -> Unit) {}",
    ]);
    plain().report(
        Nothing,
        &[
            "override fun «h»(f: (Int) -> Int) {}",
            "override fun «h»(f: suspend (Int) -> Unit) {}",
            "override fun «sh»(f: () -> Unit) {}",
        ],
    );
}

#[test]
fn a_type_argument_of_a_parameter_is_compared_exactly() {
    plain().are_clean(&[
        "override fun l(a: List<String>) {}",
        "override fun l(a: List<Text>) {}",
    ]);
    plain().report(
        Nothing,
        &[
            "override fun «l»(a: List<Int>) {}",
            "override fun «l»(a: List<String?>) {}",
        ],
    );
}

#[test]
fn a_result_is_any_subtype() {
    plain().are_clean(&[
        "override fun any(): Any = 1",
        "override fun any(): Unit {}",
        "override fun any() {}",
        "override fun any(): Nothing? = null",
        "override fun cs(): String = \"\"",
        "override fun cs(): Text = \"\"",
        "override fun cs(): Nothing = TODO()",
        "override fun ls(): List<String> = listOf()",
        "override fun ls(): MutableList<String> = mutableListOf()",
        "override fun fn(): (Any) -> String = { \"\" }",
        "override fun fn(): (Text) -> Any = { \"\" }",
    ]);
    plain().report(
        ReturnType,
        &[
            "override fun «cs»(): String? = \"\"",
            "override fun «ls»(): List<Any> = listOf()",
            "override fun «ls»(): List<CharSequence?> = listOf()",
            "override fun «ms»(): MutableList<String> = mutableListOf()",
            "override fun «ms»(): List<CharSequence> = listOf()",
            "override fun «fn»(): (String) -> Any? = { \"\" }",
            "override fun «fn»(): (Nothing) -> Any = { \"\" }",
        ],
    );
}

#[test]
fn a_member_of_a_generic_class_takes_its_type_argument() {
    generic().are_clean(&[
        "override fun take(t: String) {}",
        "override fun lst(t: List<String>) {}",
        "override fun give(): String = \"\"",
        "override var slot: String? = null",
    ]);
    generic().report(
        Nothing,
        &[
            "override fun «take»(t: String?) {}",
            "override fun «lst»(t: List<Int>) {}",
        ],
    );
    generic().report(ReturnType, &["override fun «give»(): CharSequence = \"\""]);
    generic().report(PropertyType, &["override var «slot»: String = \"\""]);
    generic().report(ValOverVar, &["override val «slot»: String? = null"]);
}

#[test]
fn a_type_parameter_passed_on_is_the_one_of_the_subclass() {
    passed_on().are_clean(&[
        "override fun take(t: E) {}",
        "override fun lst(t: List<E>) {}",
        "override fun give(): E = TODO()",
    ]);
    passed_on().report(
        Nothing,
        &[
            "override fun «take»(t: E?) {}",
            "override fun «take»(t: Any?) {}",
        ],
    );
    passed_on().report(
        ReturnType,
        &[
            "override fun «give»(): E? = null",
            "override fun «give»(): Any? = null",
        ],
    );
}

#[test]
fn a_java_member_is_read_in_kotlin_types() {
    java().are_clean(&[
        "override fun text(s: String): String = \"\"",
        "override fun text(s: String?): String? = \"\"",
        "override fun text(s: String?): String = \"\"",
        "override fun list(): List<String> = listOf()",
        "override fun list(): MutableList<String?>? = null",
        "override fun getSize(): Int = 1",
        "override fun many(vararg s: String) {}",
        "override fun many(vararg s: String?) {}",
        "override fun many(s: Array<String>) {}",
        "override fun many(s: Array<out String>) {}",
        "override fun boxed(i: Int) {}",
        "override fun boxed(i: Int?) {}",
        "override fun prim(i: Int) {}",
        "override fun gen(t: Long) {}",
        "override fun gen(t: Long?) {}",
        "override fun prot() {}",
        "public override fun prot() {}",
    ]);
    java().report(
        Nothing,
        &[
            "override fun «text»(s: Int): String = \"\"",
            "override val «size»: Int get() = 1",
            "override fun «shared»() {}",
            "override val «field»: Int = 1",
            "override fun «gen»(t: Int) {}",
        ],
    );
    java().report(
        ReturnType,
        &[
            "override fun «text»(s: String): Any = \"\"",
            "override fun «list»(): List<Int> = listOf()",
            "override fun «getSize»(): Long = 1",
        ],
    );
    java().report(FinalMember, &["override fun «last»() {}"]);
}
