// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The wildcards of a projected signature: kotlinc's rules for
//! declaration-site variance, `@JvmWildcard` and `@JvmSuppressWildcards`.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::View;

#[test]
fn a_parameter_takes_a_wildcard_for_each_type_that_has_subtypes() {
    let view = View::of(
        "
package p
open class Open
abstract class Abstract
interface Contract
sealed class Sealed
enum class Level { LOW }
annotation class Marker
class Use {
    fun classes(a: List<Open>, b: List<Abstract>, c: List<Contract>, d: List<Sealed>) {}
    fun kinds(a: List<Level>, b: List<Marker>, c: List<Any>, d: List<Any?>) {}
    fun builtins(a: List<Number>, b: List<CharSequence>, c: List<List<String>>) {}
    fun functions(a: List<() -> Unit>, b: List<(Number) -> Number>) {}
    fun <T> parameters(a: List<T>, b: List<T?>, c: List<T & Any>, d: Comparable<T>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void classes(java.util.List<? extends Open>, java.util.List<? extends Abstract>, java.util.List<? extends Contract>, java.util.List<? extends Sealed>)",
            "public final void kinds(java.util.List<? extends Level>, java.util.List<? extends Marker>, java.util.List<? extends Object>, java.util.List<? extends Object>)",
            "public final void builtins(java.util.List<? extends Number>, java.util.List<? extends CharSequence>, java.util.List<? extends java.util.List<String>>)",
            "public final void functions(java.util.List<? extends kotlin.jvm.functions.Function0<kotlin.Unit>>, java.util.List<? extends kotlin.jvm.functions.Function1<? super Number, ? extends Number>>)",
            "public final <T> void parameters(java.util.List<? extends T>, java.util.List<? extends T>, java.util.List<? extends T>, Comparable<? super T>)",
        ],
    );
}

#[test]
fn a_final_class_takes_no_covariant_wildcard() {
    let view = View::of(
        "
package p
class Final
object Only
data class Data(val x: Int)
@JvmInline value class Value(val s: String)
class Use {
    fun classes(a: List<Final>, b: List<Only>, c: List<Data>, d: List<Value>) {}
    fun builtins(a: List<Int>, b: List<String>, c: List<Unit>, d: List<IntArray>) {}
    fun near(a: List<Number>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void classes(java.util.List<Final>, java.util.List<Only>, java.util.List<Data>, java.util.List<Value>)",
            "public final void builtins(java.util.List<Integer>, java.util.List<String>, java.util.List<kotlin.Unit>, java.util.List<int[]>)",
            "public final void near(java.util.List<? extends Number>)",
        ],
    );
}

#[test]
fn a_java_class_is_final_only_when_it_says_so() {
    let view = View::beside_java(
        &[
            "
package p;
public final class Closed {}
",
            "
package p;
public class Opened {}
",
            "
package p;
public enum Level { LOW }
",
            "
package p;
public record Point(int x) {}
",
        ],
        "
package p
class Use { fun f(a: List<Closed>, b: List<Opened>, c: List<Level>, d: List<Point>) {} }
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f(java.util.List<Closed>, java.util.List<? extends Opened>, java.util.List<? extends Level>, java.util.List<Point>)",
        ],
    );
}

#[test]
fn a_final_class_with_an_imprecise_argument_still_takes_a_wildcard() {
    let view = View::of(
        "
package p
class Same<T>
class Source<out T>
class Sink<in T>
class Use {
    fun same(a: List<Same<Number>>, b: List<Same<out Number>>, c: List<Same<*>>, d: List<Same<in Number>>) {}
    fun source(a: List<Source<Number>>, b: List<Source<String>>, c: List<Source<Source<Number>>>) {}
    fun sink(a: List<Sink<Number>>, b: List<Sink<Any?>>, c: List<Sink<Any>>) {}
    fun arrays(a: List<Array<Number>>, b: List<Array<out Number>>, c: List<Array<*>>) {}
    fun moreArrays(a: List<Array<String>>, b: List<Array<in Number>>, c: List<Array<out String>>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void same(java.util.List<Same<Number>>, java.util.List<? extends Same<? extends Number>>, java.util.List<? extends Same<?>>, java.util.List<? extends Same<? super Number>>)",
            "public final void source(java.util.List<? extends Source<? extends Number>>, java.util.List<Source<String>>, java.util.List<? extends Source<? extends Source<? extends Number>>>)",
            "public final void sink(java.util.List<? extends Sink<? super Number>>, java.util.List<Sink<Object>>, java.util.List<Sink<Object>>)",
            "public final void arrays(java.util.List<Number[]>, java.util.List<? extends Number[]>, java.util.List<? extends Object[]>)",
            "public final void moreArrays(java.util.List<String[]>, java.util.List<? extends Object[]>, java.util.List<String[]>)",
        ],
    );
}

#[test]
fn a_contravariant_argument_takes_a_wildcard_unless_it_is_any() {
    let view = View::of(
        "
package p
interface Sink<in T>
interface Source<out T>
class Use {
    fun builtins(a: Comparable<Any>, b: Comparable<Any?>, c: Comparable<String>, d: Comparable<*>) {}
    fun declared(a: Sink<Any?>, b: Sink<Int>, c: Sink<Sink<Number>>, d: Sink<Source<Number>>) {}
    fun mixed(a: Source<Sink<Number>>, b: Sink<*>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void builtins(Comparable<Object>, Comparable<Object>, Comparable<? super String>, Comparable<?>)",
            "public final void declared(Sink<Object>, Sink<? super Integer>, Sink<? super Sink<? super Number>>, Sink<? super Source<? extends Number>>)",
            "public final void mixed(Source<? extends Sink<? super Number>>, Sink<?>)",
        ],
    );
}

#[test]
fn a_result_takes_no_wildcard() {
    let view = View::of(
        "
package p
interface Sink<in T>
interface Source<out T>
interface Same<T>
class Use {
    fun list(): List<Number> = TODO()
    fun map(): Map<String, List<Number>> = TODO()
    fun comparable(): Comparable<Number> = TODO()
    fun function(): (Number) -> List<Number> = TODO()
    fun array(): Array<List<Number>> = TODO()
    fun projected(): Same<out List<Number>> = TODO()
    fun redundant(): List<out Number> = TODO()
    fun mutable(): MutableList<out Number> = TODO()
    fun star(): Comparable<*> = TODO()
    val property: List<Number> = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "private final java.util.List<Number> property",
            "public Use()",
            "public final java.util.List<Number> list()",
            "public final java.util.Map<String, java.util.List<Number>> map()",
            "public final Comparable<Number> comparable()",
            "public final kotlin.jvm.functions.Function1<Number, java.util.List<Number>> function()",
            "public final java.util.List<Number>[] array()",
            "public final Same<? extends java.util.List<Number>> projected()",
            "public final java.util.List<Number> redundant()",
            "public final java.util.List<? extends Number> mutable()",
            "public final Comparable<?> star()",
            "public final java.util.List<Number> getProperty()",
        ],
    );
}

#[test]
fn a_results_consumer_holds_what_a_parameter_would() {
    let view = View::of(
        "
package p
interface Sink<in T>
interface Source<out T>
interface Same<T>
class Use {
    fun list(): Sink<List<Number>> = TODO()
    fun nested(): Sink<Sink<List<Number>>> = TODO()
    fun source(): Sink<Source<List<Number>>> = TODO()
    fun same(): Sink<Same<List<Number>>> = TODO()
    fun projected(): Same<in List<Number>> = TODO()
    fun function(): (List<Number>) -> List<Number> = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final Sink<java.util.List<? extends Number>> list()",
            "public final Sink<Sink<? super java.util.List<? extends Number>>> nested()",
            "public final Sink<Source<? extends java.util.List<? extends Number>>> source()",
            "public final Sink<Same<java.util.List<? extends Number>>> same()",
            "public final Same<? super java.util.List<? extends Number>> projected()",
            "public final kotlin.jvm.functions.Function1<java.util.List<? extends Number>, java.util.List<Number>> function()",
        ],
    );
}

#[test]
fn an_invariant_argument_is_mapped_as_a_result() {
    let view = View::of(
        "
package p
interface Sink<in T>
interface Source<out T>
interface Same<T>
class Use {
    fun lists(a: MutableList<List<Number>>, b: Same<List<Number>>, c: List<MutableList<Number>>) {}
    fun deep(a: List<MutableList<List<Number>>>, b: Map<List<Number>, List<Number>>) {}
    fun sink(a: Same<Sink<List<Number>>>, b: Same<Same<Source<Number>>>) {}
    fun chained(a: Source<Same<Source<Number>>>, b: Sink<Same<Source<Number>>>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void lists(java.util.List<java.util.List<Number>>, Same<java.util.List<Number>>, java.util.List<? extends java.util.List<Number>>)",
            "public final void deep(java.util.List<? extends java.util.List<java.util.List<Number>>>, java.util.Map<java.util.List<Number>, ? extends java.util.List<? extends Number>>)",
            "public final void sink(Same<Sink<java.util.List<? extends Number>>>, Same<Same<Source<Number>>>)",
            "public final void chained(Source<? extends Same<Source<Number>>>, Sink<? super Same<Source<Number>>>)",
        ],
    );
}

#[test]
fn a_written_projection_is_kept_where_it_says_something() {
    let view = View::of(
        "
package p
interface Sink<in T>
interface Same<T>
interface Both<in A, out B>
class Use {
    fun redundant(a: List<out Number>, b: List<out String>, c: Sink<in Number>) {}
    fun mutable(a: MutableList<out Number>, b: MutableList<in Number>, c: MutableList<*>, d: MutableList<out String>) {}
    fun lists(a: Same<in List<Number>>, b: Same<out List<Number>>) {}
    fun both(a: Both<Number, Number>, b: Both<*, *>) {}
    fun returned(): Same<in List<Number>> = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void redundant(java.util.List<? extends Number>, java.util.List<String>, Sink<? super Number>)",
            "public final void mutable(java.util.List<? extends Number>, java.util.List<? super Number>, java.util.List<?>, java.util.List<? extends String>)",
            "public final void lists(Same<? super java.util.List<? extends Number>>, Same<? extends java.util.List<? extends Number>>)",
            "public final void both(Both<? super Number, ? extends Number>, Both<?, ?>)",
            "public final Same<? super java.util.List<? extends Number>> returned()",
        ],
    );
}

#[test]
fn an_array_maps_its_element_by_its_projection() {
    let view = View::of(
        "
package p
interface Source<out T>
class Use {
    fun plain(a: Array<List<Number>>, b: Array<out List<Number>>, c: Array<Array<out Number>>) {}
    fun nested(a: Array<out Array<out List<Number>>>) {}
    fun projected(a: Array<in Number>, b: Array<*>) {}
    fun returned(): Array<out List<Number>> = TODO()
    fun <T> generic(a: Array<Source<T>>, b: Source<Array<T>>) {}
    fun element(a: Array<@JvmSuppressWildcards(false) List<Number>>) {}
    fun whole(a: @JvmSuppressWildcards(false) Array<List<Number>>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void plain(java.util.List<Number>[], java.util.List<? extends Number>[], Number[][])",
            "public final void nested(java.util.List<? extends Number>[][])",
            "public final void projected(Object[], Object[])",
            "public final java.util.List<Number>[] returned()",
            "public final <T> void generic(Source<T>[], Source<T[]>)",
            "public final void element(java.util.List<Number>[])",
            "public final void whole(java.util.List<? extends Number>[])",
        ],
    );
}

#[test]
fn jvm_wildcard_forces_its_own_argument() {
    let view = View::of(
        "
package p
interface Sink<in T>
class Use {
    fun finals(a: List<@JvmWildcard String>, b: List<@JvmWildcard Int>, c: Comparable<@JvmWildcard Any?>) {}
    fun invariant(a: MutableList<@JvmWildcard String>, b: MutableList<@JvmWildcard List<Number>>) {}
    fun top(a: @JvmWildcard List<Number>, b: @JvmWildcard (Number) -> Number) {}
    fun result(): List<@JvmWildcard Number> = TODO()
    fun finalResult(): List<@JvmWildcard String> = TODO()
    fun nestedResult(): List<@JvmWildcard List<Number>> = TODO()
    fun key(a: Map<@JvmWildcard Number, Number>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void finals(java.util.List<? extends String>, java.util.List<? extends Integer>, Comparable<? super Object>)",
            "public final void invariant(java.util.List<String>, java.util.List<java.util.List<? extends Number>>)",
            "public final void top(java.util.List<? extends Number>, kotlin.jvm.functions.Function1<? super Number, ? extends Number>)",
            "public final java.util.List<? extends Number> result()",
            "public final java.util.List<? extends String> finalResult()",
            "public final java.util.List<? extends java.util.List<Number>> nestedResult()",
            "public final void key(java.util.Map<Number, ? extends Number>)",
        ],
    );
}

#[test]
fn suppressing_wildcards_on_a_type_reaches_all_it_holds() {
    let view = View::of(
        "
package p
interface Sink<in T>
class Use {
    fun argument(a: List<@JvmSuppressWildcards Number>, b: List<@JvmSuppressWildcards List<Number>>) {}
    fun whole(a: @JvmSuppressWildcards List<Number>, b: @JvmSuppressWildcards (Number) -> Number) {}
    fun second(a: Map<String, @JvmSuppressWildcards Number>, b: Map<Number, Number>) {}
    fun sink(a: Sink<@JvmSuppressWildcards Number>, b: (@JvmSuppressWildcards Number) -> Unit) {}
    fun written(a: @JvmSuppressWildcards MutableList<out Number>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void argument(java.util.List<Number>, java.util.List<java.util.List<Number>>)",
            "public final void whole(java.util.List<Number>, kotlin.jvm.functions.Function1<Number, Number>)",
            "public final void second(java.util.Map<String, Number>, java.util.Map<Number, ? extends Number>)",
            "public final void sink(Sink<Number>, kotlin.jvm.functions.Function1<Number, kotlin.Unit>)",
            "public final void written(java.util.List<? extends Number>)",
        ],
    );
}

#[test]
fn allowing_wildcards_on_a_type_adds_every_one() {
    let view = View::of(
        "
package p
class Use {
    fun argument(a: List<@JvmSuppressWildcards(false) Number>, b: List<@JvmSuppressWildcards(false) String>) {}
    fun whole(a: @JvmSuppressWildcards(false) List<String>) {}
    fun result(): List<@JvmSuppressWildcards(false) Number> = TODO()
    fun wholeResult(): @JvmSuppressWildcards(false) List<Number> = TODO()
    fun named(a: @JvmSuppressWildcards(suppress = false) List<String>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void argument(java.util.List<? extends Number>, java.util.List<? extends String>)",
            "public final void whole(java.util.List<? extends String>)",
            "public final java.util.List<? extends Number> result()",
            "public final java.util.List<? extends Number> wholeResult()",
            "public final void named(java.util.List<? extends String>)",
        ],
    );
}

#[test]
fn suppressing_wildcards_on_a_function_reaches_its_whole_signature() {
    let view = View::of(
        "
package p
class Use {
    @JvmSuppressWildcards fun none(a: List<Number>, b: Comparable<Number>, c: (Number) -> Number): List<Number> = TODO()
    @JvmSuppressWildcards fun forced(a: List<@JvmWildcard Number>, b: List<@JvmWildcard List<Number>>) {}
    @JvmSuppressWildcards fun written(a: MutableList<out Number>, b: List<*>, c: List<out Number>) {}
    @JvmSuppressWildcards(false) fun all(a: List<Number>, b: List<String>): List<List<Number>> = TODO()
    @JvmSuppressWildcards(false) fun invariant(a: MutableList<List<Number>>): MutableList<List<Number>> = TODO()
    @JvmSuppressWildcards(false) fun array(): Array<List<Number>> = TODO()
    @JvmSuppressWildcards fun <V : List<Number>> bound(a: V) {}
    @JvmSuppressWildcards fun trailing(vararg a: List<Number>) {}
    fun near(a: List<Number>): List<Number> = a
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final java.util.List<Number> none(java.util.List<Number>, Comparable<Number>, kotlin.jvm.functions.Function1<Number, Number>)",
            "public final void forced(java.util.List<? extends Number>, java.util.List<? extends java.util.List<Number>>)",
            "public final void written(java.util.List<? extends Number>, java.util.List<?>, java.util.List<Number>)",
            "public final java.util.List<? extends java.util.List<? extends Number>> all(java.util.List<? extends Number>, java.util.List<? extends String>)",
            "public final java.util.List<java.util.List<? extends Number>> invariant(java.util.List<java.util.List<? extends Number>>)",
            "public final java.util.List<? extends Number>[] array()",
            "public final <V extends java.util.List<? extends Number>> void bound(V)",
            "public final void trailing(java.util.List<Number>...)",
            "public final java.util.List<Number> near(java.util.List<? extends Number>)",
        ],
    );
}

#[test]
fn suppressing_wildcards_on_a_property_reaches_its_field_alone() {
    let view = View::of(
        "
package p
class Use {
    @JvmSuppressWildcards var suppressed: List<Number> = TODO()
    @JvmSuppressWildcards(false) var allowed: List<Number> = TODO()
    @JvmSuppressWildcards(false) val read: List<Number> = TODO()
    @JvmSuppressWildcards val List<Number>.extension: List<Number> get() = TODO()
    @JvmField @JvmSuppressWildcards var field: List<Number> = TODO()
    @JvmField @JvmSuppressWildcards(false) val readField: List<String> = TODO()
    var typed: @JvmSuppressWildcards List<Number> = TODO()
    val typedAllowed: @JvmSuppressWildcards(false) List<Number> = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "private java.util.List<Number> suppressed",
            "private java.util.List<? extends Number> allowed",
            "private final java.util.List<? extends Number> read",
            "public java.util.List<Number> field",
            "public final java.util.List<? extends String> readField",
            "private java.util.List<Number> typed",
            "private final java.util.List<? extends Number> typedAllowed",
            "public Use()",
            "public final java.util.List<Number> getSuppressed()",
            "public final void setSuppressed(java.util.List<? extends Number>)",
            "public final java.util.List<Number> getAllowed()",
            "public final void setAllowed(java.util.List<? extends Number>)",
            "public final java.util.List<Number> getRead()",
            "public final java.util.List<Number> getExtension(java.util.List<? extends Number>)",
            "public final java.util.List<Number> getTyped()",
            "public final void setTyped(java.util.List<Number>)",
            "public final java.util.List<? extends Number> getTypedAllowed()",
        ],
    );
}

#[test]
fn a_field_that_can_be_written_is_mapped_as_a_parameter() {
    let view = View::of(
        "
package p
class Use {
    @JvmField var written: List<Number> = TODO()
    @JvmField val read: List<Number> = TODO()
    @JvmField var function: (Number) -> Number = TODO()
    lateinit var late: List<Number>
    var backed: Comparable<Any?> = TODO()
    val constant: List<Number> = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public java.util.List<? extends Number> written",
            "public final java.util.List<Number> read",
            "public kotlin.jvm.functions.Function1<? super Number, ? extends Number> function",
            "public java.util.List<? extends Number> late",
            "private Comparable<Object> backed",
            "private final java.util.List<Number> constant",
            "public Use()",
            "public final java.util.List<Number> getLate()",
            "public final void setLate(java.util.List<? extends Number>)",
            "public final Comparable<Object> getBacked()",
            "public final void setBacked(Comparable<Object>)",
            "public final java.util.List<Number> getConstant()",
        ],
    );
}

/// A member's own annotation still wins, and a nested class follows the outer
/// one.
#[test]
fn suppressing_wildcards_on_a_class_reaches_its_members() {
    let view = View::of(
        "
package p
@JvmSuppressWildcards class Without(x: List<Number>) {
    fun f(a: List<Number>) {}
    @JvmSuppressWildcards(false) fun own(a: List<Number>) {}
    var p: List<Number> = TODO()
    @JvmField var field: List<Number> = TODO()
    @JvmSuppressWildcards(false) var ownField: List<Number> = TODO()
    class Nested { fun f(a: List<Number>) {} }
    companion object {
        @JvmStatic fun shared(x: List<Number>) {}
        @JvmField var sharedField: List<Number> = TODO()
    }
}
@JvmSuppressWildcards(false) class With(val x: List<Number>) {
    val c: List<String> = TODO()
    fun f(): List<String> = TODO()
    class Nested { fun f(): List<String> = TODO() }
}
",
    );
    view.assert_members(
        "Without",
        &[
            "private java.util.List<Number> p",
            "public java.util.List<Number> field",
            "private java.util.List<? extends Number> ownField",
            "public static final Without.Companion Companion",
            "public static java.util.List<Number> sharedField",
            "public Without(java.util.List<Number>)",
            "public final void f(java.util.List<Number>)",
            "public final void own(java.util.List<? extends Number>)",
            "public final java.util.List<Number> getP()",
            "public final void setP(java.util.List<Number>)",
            "public final java.util.List<Number> getOwnField()",
            "public final void setOwnField(java.util.List<Number>)",
            "public static final void shared(java.util.List<Number>)",
        ],
    );
    view.assert_members(
        "Without.Nested",
        &[
            "public Nested()",
            "public final void f(java.util.List<Number>)",
        ],
    );
    view.assert_members(
        "Without.Companion",
        &[
            "private Companion()",
            "public final void shared(java.util.List<Number>)",
        ],
    );
    view.assert_members(
        "With",
        &[
            "private final java.util.List<? extends Number> x",
            "private final java.util.List<? extends String> c",
            "public With(java.util.List<? extends Number>)",
            "public final java.util.List<? extends Number> getX()",
            "public final java.util.List<? extends String> getC()",
            "public final java.util.List<? extends String> f()",
        ],
    );
    view.assert_members(
        "With.Nested",
        &[
            "public Nested()",
            "public final java.util.List<? extends String> f()",
        ],
    );
}

/// It belongs to the property, so only the field follows it.
#[test]
fn an_annotation_on_a_constructor_property_leaves_the_parameter() {
    let view = View::of(
        "
package p
class Use(@JvmSuppressWildcards val a: List<Number>, val b: @JvmSuppressWildcards List<Number>, val c: List<Number>)
",
    );
    view.assert_members(
        "Use",
        &[
            "private final java.util.List<Number> a",
            "private final java.util.List<Number> b",
            "private final java.util.List<Number> c",
            "public Use(java.util.List<? extends Number>, java.util.List<Number>, java.util.List<? extends Number>)",
            "public final java.util.List<Number> getA()",
            "public final java.util.List<Number> getB()",
            "public final java.util.List<Number> getC()",
        ],
    );
}

#[test]
fn an_extension_receiver_is_mapped_as_a_parameter() {
    let view = View::of(
        "
package p
class Use {
    fun List<Number>.f(a: List<Number>): List<Number> = a
    val List<Number>.p: List<Number> get() = this
    fun (@JvmSuppressWildcards List<Number>).g() {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final java.util.List<Number> f(java.util.List<? extends Number>, java.util.List<? extends Number>)",
            "public final java.util.List<Number> getP(java.util.List<? extends Number>)",
            "public final void g(java.util.List<Number>)",
        ],
    );
}
