// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JVM representation of generic, nested, and chained value classes.

use crate::jvm_view::View;

#[test]
fn a_value_class_of_an_array_or_a_mapped_class_is_that_class() {
    let view = View::of(
        "
package p
@JvmInline value class Ints(val raw: IntArray)
@JvmInline value class Boxes(val raw: Array<Int>)
@JvmInline value class Rows<T>(val raw: Array<T>)
@JvmInline value class Text(val raw: CharSequence)
@JvmInline value class Whole(val raw: Any)
@JvmInline value class Waiting(val raw: suspend (Int) -> Unit)
class Use {
    fun arrays(a: Ints, b: Boxes, c: Rows<String>, d: Ints?) {}
    fun mapped(a: Text, b: Whole) {}
    fun function(a: Waiting) {}
    fun result(): Ints = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void arrays-cDq9xw8(int[], Integer[], Object[], int[])",
            "public final void mapped-KCA9T_8(CharSequence, Object)",
            "public final void function-s6VUxho(kotlin.jvm.functions.Function2<? super Integer, ? super kotlin.coroutines.Continuation<? super kotlin.Unit>, ? extends Object>)",
            "public final int[] result-D9iYMEY()",
        ],
    );
}

/// An array of a generic class keeps the use's argument.
#[test]
fn an_array_of_a_type_parameter_holds_what_the_parameter_erases_to() {
    let view = View::of(
        "
package p
@JvmInline value class Rows<T>(val raw: Array<T>)
@JvmInline value class Texts<T : CharSequence>(val raw: Array<T>)
@JvmInline value class Lists<T>(val raw: Array<List<T>>)
@JvmInline value class Outs<T>(val raw: Array<out T>)
@JvmInline value class Grid<T>(val raw: Array<Array<T>>)
@JvmInline value class Chain<T : U, U : CharSequence>(val raw: Array<T>)
@JvmInline value class Inside<T>(val raw: List<Array<T>>)
class Use<V> {
    fun f(a: Rows<String>, b: Texts<String>, c: Lists<String>, d: Outs<String>, e: Grid<String>) {}
    fun stars(a: Rows<*>, b: Texts<*>, c: Outs<*>, d: Grid<*>) {}
    fun projected(a: Rows<out Number>, b: Rows<in Number>, c: Rows<V>, d: Rows<Int>) {}
    fun nullable(a: Rows<String>?, b: Texts<String>?) {}
    fun chained(a: Chain<String, String>, b: Inside<String>) {}
    fun <C : CharSequence> generic(a: Chain<C, C>, b: Chain<*, *>, c: Chain<*, String>) {}
    fun result(): Rows<String> = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f-Ey3XQFs(Object[], CharSequence[], java.util.List<String>[], Object[], Object[][])",
            "public final void stars-RfCpSsQ(Object[], CharSequence[], Object[], Object[][])",
            "public final void projected-yuwtosk(Object[], Object[], Object[], Object[])",
            "public final void nullable-LeqvPP0(Object[], CharSequence[])",
            "public final void chained-J-xdjg0(String[], java.util.List<String[]>)",
            "public final <C extends CharSequence> void generic-tydZ_yA(C[], CharSequence[], String[])",
            "public final Object[] result-69ITW0Q()",
        ],
    );
}

/// An argument's projection is gone from what the class wraps, and a star is
/// the bound.
#[test]
fn a_projected_argument_of_a_value_class_is_its_type() {
    let view = View::of(
        "
package p
interface Sink<in T>
@JvmInline value class Reads<T : Number>(val raw: List<T>)
@JvmInline value class Writes<T : Number>(val raw: MutableList<T>)
@JvmInline value class Maps<T : Number>(val raw: (T) -> T)
@JvmInline value class Takes<T : Number>(val raw: Sink<T>)
@JvmInline value class Rows<T : Number>(val raw: List<List<T>>)
@JvmInline value class Outs<T : Number>(val raw: List<out T>)
@JvmInline value class Ins<T : Number>(val raw: MutableList<in T>)
@JvmInline value class Nulls<T>(val raw: MutableList<T?>)
class Use {
    fun stars(a: Reads<*>, b: Writes<*>, c: Maps<*>, d: Takes<*>) {}
    fun nested(a: Rows<*>, b: Outs<*>, c: Ins<*>, d: Nulls<*>) {}
    fun outs(a: Reads<out Int>, b: Writes<out Int>, c: Maps<out Int>, d: Takes<out Int>) {}
    fun ins(a: Reads<in Int>, b: Writes<in Int>, c: Maps<in Int>, d: Takes<in Int>) {}
    fun inside(a: Rows<out Int>, b: Outs<in Int>, c: Ins<out Int>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void stars-IEt-Ofg(java.util.List<? extends Number>, java.util.List<Number>, kotlin.jvm.functions.Function1<? super Number, ? extends Number>, Sink<? super Number>)",
            "public final void nested-ZgpVbuc(java.util.List<? extends java.util.List<? extends Number>>, java.util.List<? extends Number>, java.util.List<? super Number>, java.util.List<Object>)",
            "public final void outs-IEt-Ofg(java.util.List<Integer>, java.util.List<Integer>, kotlin.jvm.functions.Function1<? super Integer, Integer>, Sink<? super Integer>)",
            "public final void ins-IEt-Ofg(java.util.List<Integer>, java.util.List<Integer>, kotlin.jvm.functions.Function1<? super Integer, Integer>, Sink<? super Integer>)",
            "public final void inside-MDwY_j0(java.util.List<? extends java.util.List<Integer>>, java.util.List<Integer>, java.util.List<? super Integer>)",
        ],
    );
}

#[test]
fn a_chain_of_value_classes_is_what_the_last_one_wraps() {
    let view = View::among(
        &["
package q
@JvmInline value class First(val raw: Second)
@JvmInline value class Second(val raw: Third<String>)
@JvmInline value class Third<T>(val raw: List<T>)
"],
        "
package p
import q.First
import q.Second
import q.Third
class Use {
    fun f(a: First, b: Second, c: Third<Int>) {}
    fun g(a: First?, b: Second?, c: Third<Int>?): First? = a
    fun boxed(a: List<First>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f-PK8vhms(java.util.List<? extends String>, java.util.List<? extends String>, java.util.List<Integer>)",
            "public final java.util.List<? extends String> g-RTkmQoI(java.util.List<? extends String>, java.util.List<? extends String>, java.util.List<Integer>)",
            "public final void boxed(java.util.List<q.First>)",
        ],
    );
}

#[test]
fn a_value_class_written_by_its_full_name_is_unboxed() {
    let view = View::among(
        &["
package q.r
@JvmInline value class Id(val raw: Int)
class Outer { @JvmInline value class Key(val raw: String) }
"],
        "
package p
import q.r.Outer
import q.r.Id as Renamed
class Use {
    fun full(a: q.r.Id): q.r.Id = a
    fun nested(a: q.r.Outer.Key, b: Outer.Key) {}
    fun renamed(a: Renamed) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final int full-Pzh_e_g(int)",
            "public final void nested-0RATxyM(String, String)",
            "public final void renamed-g7O57cc(int)",
        ],
    );
}

/// The compiler puts the use's arguments into the bound of the wrapped
/// parameter.
#[test]
fn a_type_parameter_bounded_by_another_is_its_argument() {
    let view = View::of(
        "
package p
@JvmInline value class Chained<T : U, U : CharSequence>(val raw: T)
@JvmInline value class Unbounded<T : U, U>(val raw: T)
@JvmInline value class NullUnbounded<T : U, U>(val raw: T?)
@JvmInline value class Listed<T : List<U>, U>(val raw: T)
@JvmInline value class Deep<T : U, U : V, V : CharSequence>(val raw: T)
@JvmInline value class Inner<T : Chained<U, U>, U : CharSequence>(val raw: T)
class Use<U> {
    fun chained(a: Chained<String, String>, b: Chained<*, *>, c: Chained<*, String>) {}
    fun projected(a: Chained<out String, out String>, b: Chained<in String, in String>) {}
    fun unbounded(a: Unbounded<Int, Int>, b: Unbounded<*, *>, c: Unbounded<String?, String?>) {}
    fun parameter(a: Unbounded<U, U>, b: NullUnbounded<String, String>) {}
    fun listed(a: Listed<List<Number>, Number>) {}
    fun deep(a: Deep<String, String, String>, b: Deep<String, String, CharSequence>, c: Deep<*, *, *>) {}
    fun inner(a: Inner<Chained<String, String>, String>) {}
    fun nullable(a: Unbounded<Int, Int>?, b: Chained<String, String>?, c: Unbounded<String?, String?>?) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void chained-lNo-Lco(String, CharSequence, String)",
            "public final void projected-qkut0qA(String, String)",
            "public final void unbounded-PcsicCE(Integer, Object, String)",
            "public final void parameter-hLaejzk(Object, String)",
            "public final void listed-LNwLIGg(java.util.List<? extends Number>)",
            "public final void deep-_5eEcX8(String, String, CharSequence)",
            "public final void inner-wobmaj8(String)",
            "public final void nullable-DaKoECA(Unbounded<Integer, Integer>, String, Unbounded<String, String>)",
        ],
    );
}

#[test]
fn a_bound_of_another_file_reads_that_files_imports() {
    let view = View::among(
        &[
            "
package q
import r.Token
import r.Tokens as Renamed
@JvmInline value class Held<T : Token>(val raw: T)
@JvmInline value class Aliased<T : Renamed>(val raw: T?)
",
            "
package r
open class Token
typealias Tokens = List<Token>
",
        ],
        "
package p
import q.Held
import q.Aliased
class Use {
    fun f(a: Held<*>, b: Aliased<*>) {}
    class Token
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f-8lTz-AE(r.Token, java.util.List<? extends r.Token>)",
        ],
    );
}

#[test]
fn value_class_unboxing_defers_unused_generic_arguments() {
    use std::fmt::Write as _;
    let mut source = String::from("package p\n");
    for i in 0..28 {
        writeln!(
            source,
            "@JvmInline value class W{i}<T>(val raw: W{}<Pair<T,T>>)",
            i + 1
        )
        .unwrap();
    }
    source.push_str(
        "@JvmInline value class W28<T>(val raw: Int)\nclass Use { fun f(x: W0<String>) {} }",
    );
    let view = View::of(&source);
    assert!(
        view.members("Use")
            .iter()
            .any(|m| m.contains("void f-") && m.ends_with("(int)"))
    );
}

#[test]
fn mutually_recursive_value_class_representation_terminates() {
    let view = View::of(
        "package p\n@JvmInline value class A(val raw: B)\n@JvmInline value class B(val raw: A)\nclass Use { fun f(x: A) {} }",
    );
    assert!(view.members("Use").iter().any(|m| m.contains("void f-")));
}

#[test]
fn value_class_unboxing_preserves_arguments_used_by_the_terminal_type() {
    let view = View::of(
        "package p\n@JvmInline value class First<A>(val raw: Second<List<A>>)\n@JvmInline value class Second<B>(val raw: Map<B,B>)\nclass Use { fun f(x: First<String>) {} }",
    );
    view.assert_members("Use", &[
        "public Use()",
        "public final void f-pBEZErg(java.util.Map<java.util.List<String>, ? extends java.util.List<String>>)",
    ]);
}

/// Kotlinc 2.5.0 stops at a repeated value-class declaration even for a
/// finite application. A distinct wrapper still reaches its representation.
#[test]
fn repeated_value_class_applications_keep_the_compiler_representation() {
    let view = View::of(
        "package p\n@JvmInline value class Chained<T:U,U:Any>(val raw:T)\n@JvmInline value class Other<T:U,U:Any>(val raw:T)\nclass Use { fun a(x:Chained<Chained<String,String>,Chained<String,String>>) {} fun b(x:Chained<Other<String,String>,Other<String,String>>) {} }",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void a-m6UEYnI(Chained<String, String>)",
            "public final void b-m6UEYnI(String)",
        ],
    );
}
