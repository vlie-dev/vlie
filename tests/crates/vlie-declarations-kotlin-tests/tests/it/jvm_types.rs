// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JVM type of each Kotlin type a declaration writes.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::View;

#[test]
fn a_primitive_is_a_jvm_primitive_only_where_it_cant_be_null() {
    let view = View::of(
        "
package p
class Prims {
    fun plain(a: Boolean, b: Byte, c: Short, d: Int, e: Long, f: Float, g: Double, h: Char) {}
    fun nullable(a: Boolean?, b: Byte?, c: Short?, d: Int?, e: Long?, f: Float?, g: Double?, h: Char?) {}
    fun arguments(a: List<Boolean>, b: List<Byte>, c: List<Short>, d: List<Int>) {}
    fun moreArguments(e: List<Long>, f: List<Float>, g: List<Double>, h: List<Char>) {}
    fun returned(): Int = 1
    fun returnedNullable(): Int? = 1
    val field: Long = 1L
    val nullableField: Long? = 1L
}
",
    );
    view.assert_members(
        "Prims",
        &[
            "private final long field",
            "private final Long nullableField",
            "public Prims()",
            "public final void plain(boolean, byte, short, int, long, float, double, char)",
            "public final void nullable(Boolean, Byte, Short, Integer, Long, Float, Double, Character)",
            "public final void arguments(java.util.List<Boolean>, java.util.List<Byte>, java.util.List<Short>, java.util.List<Integer>)",
            "public final void moreArguments(java.util.List<Long>, java.util.List<Float>, java.util.List<Double>, java.util.List<Character>)",
            "public final int returned()",
            "public final Integer returnedNullable()",
            "public final long getField()",
            "public final Long getNullableField()",
        ],
    );
}

#[test]
fn a_primitive_array_is_an_array_of_primitives() {
    let view = View::of(
        "
package p
class Arrays {
    fun plain(a: BooleanArray, b: ByteArray, c: ShortArray, d: IntArray) {}
    fun more(e: LongArray, f: FloatArray, g: DoubleArray, h: CharArray) {}
    fun nullable(a: IntArray?): IntArray? = a
    fun boxed(a: Array<Int>, b: Array<Int?>, c: Array<String>?) {}
    fun nested(a: Array<IntArray>, b: Array<Array<Int>>) {}
    fun <T> generic(a: Array<T>): Array<T> = a
    fun objects(a: Array<Unit>, b: Array<Any>) {}
}
",
    );
    view.assert_members(
        "Arrays",
        &[
            "public Arrays()",
            "public final void plain(boolean[], byte[], short[], int[])",
            "public final void more(long[], float[], double[], char[])",
            "public final int[] nullable(int[])",
            "public final void boxed(Integer[], Integer[], String[])",
            "public final void nested(int[][], Integer[][])",
            "public final <T> T[] generic(T[])",
            "public final void objects(kotlin.Unit[], Object[])",
        ],
    );
}

#[test]
fn a_vararg_is_an_array_of_its_element() {
    let view = View::of(
        "
package p
class Varargs {
    fun primitives(vararg a: Int) {}
    fun nullable(vararg a: Int?) {}
    fun lists(vararg a: List<Number>) {}
    fun arrays(vararg a: Array<Int>) {}
    fun <T> generic(a: T, vararg b: T) {}
    fun inTheMiddle(vararg a: Int, b: Int) {}
    fun functions(vararg a: (Number) -> Number) {}
    fun suppressed(vararg a: @JvmSuppressWildcards List<Number>) {}
    fun forced(vararg a: @JvmSuppressWildcards(false) List<String>) {}
}
",
    );
    view.assert_members(
        "Varargs",
        &[
            "public Varargs()",
            "public final void primitives(int...)",
            "public final void nullable(Integer...)",
            "public final void lists(java.util.List<? extends Number>...)",
            "public final void arrays(Integer[]...)",
            "public final <T> void generic(T, T...)",
            "public final void inTheMiddle(int[], int)",
            "public final void functions(kotlin.jvm.functions.Function1<? super Number, ? extends Number>...)",
            "public final void suppressed(java.util.List<Number>...)",
            "public final void forced(java.util.List<? extends String>...)",
        ],
    );
}

#[test]
fn unit_is_void_only_as_a_result() {
    let view = View::of(
        "
package p
class Units {
    fun implicit() {}
    fun written(): Unit {}
    fun nullable(): Unit? = null
    fun parameter(u: Unit) {}
    fun argument(u: List<Unit>): List<Unit> = u
    val property: Unit = Unit
}
",
    );
    view.assert_members(
        "Units",
        &[
            "private final kotlin.Unit property",
            "public Units()",
            "public final void implicit()",
            "public final void written()",
            "public final kotlin.Unit nullable()",
            "public final void parameter(kotlin.Unit)",
            "public final java.util.List<kotlin.Unit> argument(java.util.List<kotlin.Unit>)",
            "public final kotlin.Unit getProperty()",
        ],
    );
}

/// An `in` position takes it as an unbounded wildcard.
#[test]
fn nothing_is_void_and_erases_the_class_it_is_an_argument_of() {
    let view = View::of(
        "
package p
interface Source<out T>
interface Sink<in T>
interface Same<T>
class Nothings {
    fun returned(): Nothing = TODO()
    fun nullable(): Nothing? = null
    fun parameter(x: Nothing?) {}
    fun list(x: List<Nothing>): List<Nothing> = x
    fun nested(x: List<List<Nothing>>) {}
    fun nullableArgument(x: List<Nothing?>) {}
    fun map(x: Map<String, Nothing>) {}
    fun consumer(x: Comparable<Nothing>) {}
    fun declared(x: Same<Nothing>, y: Sink<Nothing>, z: Source<Nothing>) {}
    fun nullableSink(x: Sink<Nothing?>) {}
    fun nestedSame(x: Same<Same<Nothing>>, y: Array<Source<Nothing>>) {}
    fun functions(x: () -> Nothing, y: (Nothing) -> Unit, z: (Nothing?) -> Unit) {}
}
",
    );
    view.assert_members(
        "Nothings",
        &[
            "public Nothings()",
            "public final Void returned()",
            "public final Void nullable()",
            "public final void parameter(Void)",
            "public final java.util.List list(java.util.List)",
            "public final void nested(java.util.List<? extends java.util.List>)",
            "public final void nullableArgument(java.util.List)",
            "public final void map(java.util.Map)",
            "public final void consumer(Comparable<?>)",
            "public final void declared(Same, Sink<?>, Source)",
            "public final void nullableSink(Sink)",
            "public final void nestedSame(Same<Same>, Source[])",
            "public final void functions(kotlin.jvm.functions.Function0, kotlin.jvm.functions.Function1<?, kotlin.Unit>, kotlin.jvm.functions.Function1)",
        ],
    );
}

#[test]
fn a_builtin_class_is_its_java_counterpart() {
    let view = View::of(
        "
package p
class Mapped {
    fun lang(a: Any, b: String, c: CharSequence, d: Number, e: Throwable, f: Annotation) {}
    fun generic(a: Comparable<*>, b: Enum<*>, c: Cloneable) {}
    fun collections(a: Iterable<*>, b: Collection<*>, c: List<*>, d: Set<*>, e: Map<*, *>) {}
    fun iterators(a: Iterator<*>, b: ListIterator<*>, c: Map.Entry<*, *>) {}
    fun nullable(a: Any?, b: String?, c: List<String>?) {}
}
",
    );
    view.assert_members(
        "Mapped",
        &[
            "public Mapped()",
            "public final void lang(Object, String, CharSequence, Number, Throwable, java.lang.annotation.Annotation)",
            "public final void generic(Comparable<?>, Enum<?>, Cloneable)",
            "public final void collections(Iterable<?>, java.util.Collection<?>, java.util.List<?>, java.util.Set<?>, java.util.Map<?, ?>)",
            "public final void iterators(java.util.Iterator<?>, java.util.ListIterator<?>, java.util.Map.Entry<?, ?>)",
            "public final void nullable(Object, String, java.util.List<String>)",
        ],
    );
}

#[test]
fn a_mutable_collection_is_the_java_class_of_the_read_only_one() {
    let view = View::of(
        "
package p
class Mapped {
    fun iterables(a: MutableIterable<Any>, b: MutableCollection<Any>, c: MutableList<Any>) {}
    fun more(d: MutableSet<Any>, e: MutableMap<Any, Any>) {}
    fun iterators(f: MutableIterator<Any>, g: MutableListIterator<Any>) {}
    fun entries(h: MutableMap.MutableEntry<Any, Any>) {}
}
",
    );
    view.assert_members(
        "Mapped",
        &[
            "public Mapped()",
            "public final void iterables(Iterable<? extends Object>, java.util.Collection<Object>, java.util.List<Object>)",
            "public final void more(java.util.Set<Object>, java.util.Map<Object, Object>)",
            "public final void iterators(java.util.Iterator<? extends Object>, java.util.ListIterator<Object>)",
            "public final void entries(java.util.Map.Entry<Object, Object>)",
        ],
    );
}

#[test]
fn a_qualified_name_maps_like_the_simple_one() {
    let view = View::of(
        "
package p
class Qualified {
    fun primitives(a: kotlin.Int, b: kotlin.IntArray, c: kotlin.Array<kotlin.Int>, d: kotlin.Int?) {}
    fun collections(a: kotlin.collections.List<Number>, b: kotlin.collections.Map.Entry<Number, Number>) {}
    fun lang(a: kotlin.Comparable<Number>, b: kotlin.Any?, c: kotlin.Cloneable): kotlin.Unit {}
    fun function(a: kotlin.Function1<Number, Number>) {}
}
",
    );
    view.assert_members(
        "Qualified",
        &[
            "public Qualified()",
            "public final void primitives(int, int[], Integer[], Integer)",
            "public final void collections(java.util.List<? extends Number>, java.util.Map.Entry<? extends Number, ? extends Number>)",
            "public final void lang(Comparable<? super Number>, Object, Cloneable)",
            "public final void function(kotlin.jvm.functions.Function1<? super Number, ? extends Number>)",
        ],
    );
}

#[test]
fn a_declaration_of_the_file_shadows_a_builtin() {
    let view = View::of(
        "
package p
class Number
interface List<T>
typealias Short = String
class Use {
    fun f(a: Number, b: List<Int>, c: Short) {}
    class Int
    fun g(a: Int) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f(Number, List<Use.Int>, String)",
            "public final void g(Use.Int)",
        ],
    );
}

/// So does a class a star import of the file names.
#[test]
fn a_class_of_the_package_shadows_a_builtin() {
    let view = View::among(
        &[
            "
package p
class Number
interface List<T>
",
            "
package q
class CharSequence
",
        ],
        "
package p
import q.*
class Use {
    fun f(a: Number, b: List<Int>, c: kotlin.Number, d: CharSequence): Number = a
    fun near(a: Comparable<Int>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final Number f(Number, List<Integer>, Number, CharSequence)",
            "public final void near(Comparable<? super Integer>)",
        ],
    );
}

#[test]
fn an_import_shadows_a_builtin() {
    let view = View::among(
        &["
package q
class String
class Outer { class Entry }
interface Box<T>
"],
        "
package p
import q.String
import q.Outer as Map
import q.Box as List
class Use { fun f(a: String, b: Map.Entry, c: List<Int>, d: kotlin.String) {} }
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f(q.String, q.Outer.Entry, q.Box<Integer>, String)",
        ],
    );
}

#[test]
fn a_type_parameter_shadows_a_builtin() {
    let view = View::of(
        "
package p
class Use<Int> {
    fun f(a: Int): Int = a
    fun <String> g(a: String, b: Int) {}
    fun near(a: kotlin.Int, b: String) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final Int f(Int)",
            "public final <String> void g(String, Int)",
            "public final void near(int, String)",
        ],
    );
}

#[test]
fn a_functions_type_parameter_shadows_a_builtin_and_an_alias() {
    let view = View::of(
        "
package p
typealias Ints = List<Int>
class Use {
    fun <Nothing> nothing(a: List<Nothing>, b: Nothing): Nothing = b
    suspend fun <Nothing> waiting(): Nothing = TODO()
    fun <String> final(a: List<String>, b: Comparable<String>) {}
    fun <Any> consumer(a: Comparable<Any>) {}
    fun <Ints> alias(a: Ints, b: List<Ints>): Ints = a
    fun <Unit> unit(): Unit = TODO()
    fun near(a: List<String>, b: Ints) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final <Nothing> Nothing nothing(java.util.List<? extends Nothing>, Nothing)",
            "public final <Nothing> Object waiting(kotlin.coroutines.Continuation<? super Nothing>)",
            "public final <String> void final(java.util.List<? extends String>, Comparable<? super String>)",
            "public final <Any> void consumer(Comparable<? super Any>)",
            "public final <Ints> Ints alias(Ints, java.util.List<? extends Ints>)",
            "public final <Unit> Unit unit()",
            "public final void near(java.util.List<String>, java.util.List<Integer>)",
        ],
    );
}

#[test]
fn a_function_type_is_a_function_interface() {
    let view = View::of(
        "
package p
class Functions {
    fun plain(a: () -> Unit, b: (Int) -> String, c: String.(Number) -> Number) {}
    fun nullable(a: ((Number) -> Unit)?) {}
    fun named(a: (x: Any?) -> Unit, b: (Any) -> Any) {}
    fun nested(a: (List<Number>) -> List<Number>, b: ((Number) -> Unit) -> Unit) {}
    fun returning(a: () -> (() -> Number)): (Number) -> Number = TODO()
    fun finals(a: (String) -> String) {}
    fun starred(a: Function1<*, Number>) {}
}
",
    );
    view.assert_members(
        "Functions",
        &[
            "public Functions()",
            "public final void plain(kotlin.jvm.functions.Function0<kotlin.Unit>, kotlin.jvm.functions.Function1<? super Integer, String>, kotlin.jvm.functions.Function2<? super String, ? super Number, ? extends Number>)",
            "public final void nullable(kotlin.jvm.functions.Function1<? super Number, kotlin.Unit>)",
            "public final void named(kotlin.jvm.functions.Function1<Object, kotlin.Unit>, kotlin.jvm.functions.Function1<Object, ? extends Object>)",
            "public final void nested(kotlin.jvm.functions.Function1<? super java.util.List<? extends Number>, ? extends java.util.List<? extends Number>>, kotlin.jvm.functions.Function1<? super kotlin.jvm.functions.Function1<? super Number, kotlin.Unit>, kotlin.Unit>)",
            "public final kotlin.jvm.functions.Function1<Number, Number> returning(kotlin.jvm.functions.Function0<? extends kotlin.jvm.functions.Function0<? extends Number>>)",
            "public final void finals(kotlin.jvm.functions.Function1<? super String, String>)",
            "public final void starred(kotlin.jvm.functions.Function1<?, ? extends Number>)",
        ],
    );
}

#[test]
fn a_function_type_counts_its_contexts() {
    let view = View::of(
        "
package p
class Functions {
    fun f(a: context(String) (Int) -> Unit, b: context(String, Number) Int.(Long) -> Unit) {}
}
",
    );
    view.assert_members(
        "Functions",
        &[
            "public Functions()",
            "public final void f(kotlin.jvm.functions.Function2<? super String, ? super Integer, kotlin.Unit>, kotlin.jvm.functions.Function4<? super String, ? super Number, ? super Integer, ? super Long, kotlin.Unit>)",
        ],
    );
}

#[test]
fn a_suspend_function_type_takes_a_continuation() {
    let view = View::of(
        "
package p
class Functions {
    fun unit(a: suspend () -> Unit) {}
    fun number(a: suspend (Int) -> Number) {}
    fun receiver(a: suspend Number.(Int) -> List<Number>) {}
    fun nothing(a: suspend () -> Nothing) {}
    fun nullable(a: (suspend () -> String)?) {}
    fun returned(): suspend (Number) -> Number = TODO()
    fun returnedList(): suspend () -> List<Number> = TODO()
    fun suppressed(a: @JvmSuppressWildcards suspend (Number) -> Number) {}
}
",
    );
    view.assert_members(
        "Functions",
        &[
            "public Functions()",
            "public final void unit(kotlin.jvm.functions.Function1<? super kotlin.coroutines.Continuation<? super kotlin.Unit>, ? extends Object>)",
            "public final void number(kotlin.jvm.functions.Function2<? super Integer, ? super kotlin.coroutines.Continuation<? super Number>, ? extends Object>)",
            "public final void receiver(kotlin.jvm.functions.Function3<? super Number, ? super Integer, ? super kotlin.coroutines.Continuation<? super java.util.List<? extends Number>>, ? extends Object>)",
            "public final void nothing(kotlin.jvm.functions.Function1<? super kotlin.coroutines.Continuation<?>, ? extends Object>)",
            "public final void nullable(kotlin.jvm.functions.Function1<? super kotlin.coroutines.Continuation<? super String>, ? extends Object>)",
            "public final kotlin.jvm.functions.Function2<Number, kotlin.coroutines.Continuation<? super Number>, Object> returned()",
            "public final kotlin.jvm.functions.Function1<kotlin.coroutines.Continuation<? super java.util.List<? extends Number>>, Object> returnedList()",
            "public final void suppressed(kotlin.jvm.functions.Function2<Number, kotlin.coroutines.Continuation<Number>, Object>)",
        ],
    );
}

/// The `suspend` one below has 22 with its continuation.
#[test]
fn a_function_type_of_many_parameters_is_a_function_n() {
    let view = View::of(
        "
package p
class Functions {
    fun most(a: (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Unit) {}
    fun more(a: (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Number) {}
    fun suspending(a: suspend (Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int, Int) -> Number) {}
}
",
    );
    view.assert_members(
        "Functions",
        &[
            "public Functions()",
            "public final void most(kotlin.jvm.functions.Function22<? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, kotlin.Unit>)",
            "public final void more(kotlin.jvm.functions.FunctionN<? extends Number>)",
            "public final void suspending(kotlin.jvm.functions.Function22<? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super Integer, ? super kotlin.coroutines.Continuation<? super Number>, ? extends Object>)",
        ],
    );
}

#[test]
fn a_written_function_interface_is_the_function_type() {
    let view = View::of(
        "
package p
import kotlin.reflect.KFunction1
import kotlin.reflect.KSuspendFunction1
class Functions {
    fun function(a: Function0<Unit>, b: Function1<Number, Number>, c: Function2<Number, List<Number>, String>) {}
    fun reflected(a: KFunction1<Number, Number>, b: KSuspendFunction1<Number, String>) {}
    fun returned(): KFunction1<Number, Number> = TODO()
}
",
    );
    view.assert_members(
        "Functions",
        &[
            "public Functions()",
            "public final void function(kotlin.jvm.functions.Function0<kotlin.Unit>, kotlin.jvm.functions.Function1<? super Number, ? extends Number>, kotlin.jvm.functions.Function2<? super Number, ? super java.util.List<? extends Number>, String>)",
            "public final void reflected(kotlin.reflect.KFunction<? extends Number>, kotlin.reflect.KFunction<String>)",
            "public final kotlin.reflect.KFunction<Number> returned()",
        ],
    );
}

#[test]
fn a_typealias_is_the_type_it_stands_for() {
    let view = View::of(
        "
package p
typealias Numbers = List<Number>
typealias Handler<T> = (T) -> Unit
typealias Plain = Int
typealias Maybe = Int?
typealias Waiting = suspend (Int) -> Unit
typealias Row = Array<Number>
typealias Ints = IntArray
typealias Done = Unit
typealias Index<T> = Map<T, List<T>>
class Uses {
    fun primitives(a: Plain, b: Plain?, c: List<Plain>, d: Maybe): Plain = a
    fun list(a: Numbers, b: Numbers?, c: List<Numbers>, d: MutableList<Numbers>): Numbers = a
    fun handlers(a: Handler<Number>, b: Handler<*>, c: Waiting) {}
    fun arrays(a: Row, b: Ints, c: Array<Plain>): Done {}
    fun index(a: Index<Number>): Index<Number> = a
    fun <T> generic(a: Index<T>) {}
    fun <T : Numbers> bounded(a: T) {}
    fun trailing(vararg a: Plain) {}
    var property: Plain = 1
    @JvmField var field: Numbers = TODO()
    suspend fun waiting(): Numbers = TODO()
}
class Implements : Comparable<Numbers> by TODO()
abstract class Extends : Comparable<Numbers>, Iterator<Plain>
",
    );
    view.assert_members(
        "Uses",
        &[
            "private int property",
            "public java.util.List<? extends Number> field",
            "public Uses()",
            "public final int primitives(int, Integer, java.util.List<Integer>, Integer)",
            "public final java.util.List<Number> list(java.util.List<? extends Number>, java.util.List<? extends Number>, java.util.List<? extends java.util.List<? extends Number>>, java.util.List<java.util.List<Number>>)",
            "public final void handlers(kotlin.jvm.functions.Function1<? super Number, kotlin.Unit>, kotlin.jvm.functions.Function1<?, kotlin.Unit>, kotlin.jvm.functions.Function2<? super Integer, ? super kotlin.coroutines.Continuation<? super kotlin.Unit>, ? extends Object>)",
            "public final void arrays(Number[], int[], Integer[])",
            "public final java.util.Map<Number, java.util.List<Number>> index(java.util.Map<Number, ? extends java.util.List<? extends Number>>)",
            "public final <T> void generic(java.util.Map<T, ? extends java.util.List<? extends T>>)",
            "public final <T extends java.util.List<? extends Number>> void bounded(T)",
            "public final void trailing(int...)",
            "public final int getProperty()",
            "public final void setProperty(int)",
            "public final Object waiting(kotlin.coroutines.Continuation<? super java.util.List<? extends Number>>)",
        ],
    );
    view.assert_headers(&[
        ("Extends", "public abstract class Extends : Comparable<java.util.List<? extends Number>>, java.util.Iterator<Integer>"),
    ]);
}

#[test]
fn an_alias_of_another_file_reads_that_files_imports() {
    let view = View::among(
        &[
            "
package q
import r.Item
typealias Items = List<Item>
",
            "
package r
open class Item
",
        ],
        "
package p
import q.Items
class Use { fun f(a: Items): Items = a }
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final java.util.List<r.Item> f(java.util.List<? extends r.Item>)",
        ],
    );
}

#[test]
fn an_inner_class_keeps_its_outer_classs_arguments() {
    let view = View::of(
        "
package p
class Outer<T> {
    inner class Inner<U>
    inner class Middle { inner class Leaf }
    class Nested<V>
}
class Use {
    fun both(a: Outer<Number>.Inner<String>, b: Outer<List<Number>>.Inner<List<Number>>) {}
    fun stars(a: Outer<out Number>.Inner<*>) {}
    fun deep(a: Outer<Int>.Middle, b: Outer<Int>.Middle.Leaf) {}
    fun nested(a: Outer.Nested<Number>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void both(Outer<Number>.Inner<String>, Outer<java.util.List<Number>>.Inner<java.util.List<Number>>)",
            "public final void stars(Outer<? extends Number>.Inner<?>)",
            "public final void deep(Outer<Integer>.Middle, Outer<Integer>.Middle.Leaf)",
            "public final void nested(Outer.Nested<Number>)",
        ],
    );
}

#[test]
fn a_definitely_non_null_type_is_its_parameter() {
    let view = View::of(
        "
package p
class Use<T> {
    fun f(a: T & Any, b: List<T & Any>): T & Any = a
    fun g(a: T?, b: List<T?>): T? = a
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final T f(T, java.util.List<? extends T>)",
            "public final T g(T, java.util.List<? extends T>)",
        ],
    );
}

#[test]
fn qualified_builtin_and_alias_ignore_same_named_type_parameter() {
    let view = View::among(
        &["package q\ntypealias Alias = kotlin.Int"],
        "package p\nclass Use<kotlin, q> { fun f(x: kotlin.Int, y: q.Alias) {} }",
    );
    assert_eq!(view.named("Use", "f"), ["public final void f(int, int)"]);
}

#[test]
fn class_header_and_body_use_distinct_classifier_scopes() {
    let view = View::of(
        "package p\nopen class Parent<T>\nclass Child : Parent<Int>() { typealias Int = String; fun f(x: Int) {} }",
    );
    view.assert_headers(&[("Child", "public final class Child : Parent<Integer>")]);
    assert_eq!(view.named("Child", "f"), ["public final void f(String)"]);
}
