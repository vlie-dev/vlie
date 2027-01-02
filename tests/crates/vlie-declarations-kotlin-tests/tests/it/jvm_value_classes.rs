// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JVM's view of Kotlin value classes: unboxed types, mangled names and
//! the static methods of the class.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::{STDLIB, View};

#[test]
fn a_value_class_is_the_type_it_wraps_where_it_can_be() {
    let view = View::of(
        "
package p
@JvmInline value class Id(val raw: Int)
@JvmInline value class Name(val raw: String)
@JvmInline value class Wrapped(val id: Id)
class Use {
    fun parameters(a: Id, b: Name, c: Wrapped) {}
    fun id(): Id = TODO()
    fun name(): Name = TODO()
    val property: Id = TODO()
    fun boxed(a: List<Id>, b: Array<Id>, c: (Id) -> Name) {}
    fun near(a: Int) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "private final int property",
            "public Use()",
            "public final void parameters-2drFSl0(int, String, int)",
            "public final int id-wp5_61Y()",
            "public final String name-9QQcKfQ()",
            "public final int getProperty-wp5_61Y()",
            "public final void boxed(java.util.List<Id>, Id[], kotlin.jvm.functions.Function1<? super Id, Name>)",
            "public final void near(int)",
        ],
    );
}

#[test]
fn a_nullable_value_class_is_boxed_only_over_what_has_its_own_null() {
    let view = View::of(
        "
package p
@JvmInline value class OfInt(val raw: Int)
@JvmInline value class OfString(val raw: String)
@JvmInline value class OfNullable(val raw: String?)
@JvmInline value class OfNullableInt(val raw: Int?)
@JvmInline value class OfValue(val raw: OfString)
@JvmInline value class OfNullableValue(val raw: OfNullable)
@JvmInline value class OfList(val raw: List<Int>)
@JvmInline value class OfFunction(val raw: () -> Unit)
class Use {
    fun int(x: OfInt?) {}
    fun string(x: OfString?) {}
    fun nullable(x: OfNullable?) {}
    fun nullableInt(x: OfNullableInt?, y: OfNullableInt) {}
    fun value(x: OfValue?) {}
    fun nullableValue(x: OfNullableValue?, y: OfNullableValue) {}
    fun list(x: OfList?) {}
    fun function(x: OfFunction?) {}
    fun result(): OfString? = null
    fun intResult(): OfInt? = null
    fun argument(x: List<OfString?>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void int-fevvg14(OfInt)",
            "public final void string-bCkyf5s(String)",
            "public final void nullable-xnW1C_o(OfNullable)",
            "public final void nullableInt-TbqV4-Q(OfNullableInt, Integer)",
            "public final void value-MEXmSmI(String)",
            "public final void nullableValue-2jQ2RHU(OfNullableValue, String)",
            "public final void list-Kkz4IiE(java.util.List<? extends Integer>)",
            "public final void function-5C0lBzQ(kotlin.jvm.functions.Function0<? extends kotlin.Unit>)",
            "public final String result-5y3iSaw()",
            "public final OfInt intResult-9E7O6iA()",
            "public final void argument(java.util.List<OfString>)",
        ],
    );
}

#[test]
fn a_generic_value_class_wraps_its_argument_or_its_bound() {
    let view = View::of(
        "
package p
@JvmInline value class Any1<T>(val raw: T)
@JvmInline value class NonNull<T : Any>(val raw: T)
@JvmInline value class Bounded<T : CharSequence>(val raw: T)
@JvmInline value class Chained<T : U, U : CharSequence>(val raw: T)
@JvmInline value class Listed<T>(val raw: List<T>)
@JvmInline value class Mapped<K, V>(val raw: Map<K, List<V>>)
@JvmInline value class Function<T>(val raw: (T) -> T)
class Use {
    fun bare(a: Any1<String>, b: NonNull<Int>, c: Bounded<String>, d: Chained<String, String>) {}
    fun nullable(a: Any1<String>?, b: NonNull<String>?, c: Bounded<String>?) {}
    fun listed(a: Listed<Number>, b: Listed<String>, c: Listed<*>, d: Listed<out Number>): Listed<Number> = a
    fun mapped(a: Mapped<String, Number>) {}
    fun <T> generic(a: Listed<T>, b: Any1<List<T>>): Any1<T> = TODO()
    fun function(a: Function<Number>) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void bare-6jCMyVc(Object, Object, CharSequence, String)",
            "public final void nullable-Pz3i4RA(Any1<String>, Object, CharSequence)",
            "public final java.util.List<Number> listed-4L_xA7U(java.util.List<? extends Number>, java.util.List<String>, java.util.List<? extends Object>, java.util.List<? extends Number>)",
            "public final void mapped-U9DEtl0(java.util.Map<String, ? extends java.util.List<? extends Number>>)",
            "public final <T> Object generic-0yu6Edg(java.util.List<? extends T>, Object)",
            "public final void function-VUts_jQ(kotlin.jvm.functions.Function1<? super Number, ? extends Number>)",
        ],
    );
}

#[test]
fn what_a_plain_value_class_wraps_is_mapped_with_every_wildcard() {
    let view = View::of(
        "
package p
@JvmInline value class Numbers(val raw: List<Number>)
@JvmInline value class Ints(val raw: List<Int>)
@JvmInline value class Function(val raw: (Number) -> Number)
class Use(val kept: Numbers) {
    fun parameter(a: Numbers, b: Ints, c: Function) {}
    fun result(): Numbers = TODO()
    var property: Numbers = TODO()
    @JvmSuppressWildcards fun suppressed(a: Numbers): Numbers = a
    fun near(a: List<Int>, b: Listed<Number>): Listed<Number> = b
}
@JvmInline value class Listed<T>(val raw: List<T>)
",
    );
    view.assert_members(
        "Use",
        &[
            "private final java.util.List<? extends Number> kept",
            "private java.util.List<? extends Number> property",
            "private Use(java.util.List<? extends Number>)",
            "public final java.util.List<? extends Number> getKept-xJEEGsM()",
            "public final void parameter-Ut_R9Ic(java.util.List<? extends Number>, java.util.List<? extends Integer>, kotlin.jvm.functions.Function1<? super Number, ? extends Number>)",
            "public final java.util.List<? extends Number> result-xJEEGsM()",
            "public final java.util.List<? extends Number> getProperty-xJEEGsM()",
            "public final void setProperty-jVrEDLA(java.util.List<? extends Number>)",
            "public final java.util.List<? extends Number> suppressed-dQfsDOo(java.util.List<? extends Number>)",
            "public final java.util.List<Number> near-roVaf-I(java.util.List<Integer>, java.util.List<? extends Number>)",
        ],
    );
}

#[test]
fn a_value_class_of_another_file_reads_that_files_names() {
    let view = View::among(
        &[
            "
package q
import r.Item
import r.Items as Renamed
@JvmInline value class Single(val raw: Item)
@JvmInline value class Many(val raw: List<Item>)
@JvmInline value class Aliased(val raw: Renamed)
@JvmInline value class Local(val raw: Near)
@JvmInline value class Nested(val raw: Outer.Inner)
open class Near
class Outer { class Inner }
",
            "
package r
open class Item
typealias Items = List<Item>
",
        ],
        "
package p
import q.*
class Use {
    fun f(a: Single, b: Many, c: Aliased, d: Local, e: Nested) {}
    class Near
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f-2t-FbzU(r.Item, java.util.List<? extends r.Item>, java.util.List<? extends r.Item>, q.Near, q.Outer.Inner)",
        ],
    );
}

#[test]
fn a_nested_value_class_is_found_through_its_scope() {
    let view = View::of(
        "
package p
class Use {
    @JvmInline value class Key(val raw: String) {
        @JvmInline value class Deep(val raw: String)
    }
    fun key(a: Key) {}
    fun deep(a: Key.Deep) {}
}
class Near { class Key; fun key(a: Key) {} }
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void key-eXkOmOw(String)",
            "public final void deep-BBOC9E8(String)",
        ],
    );
    view.assert_members(
        "Near",
        &["public Near()", "public final void key(Near.Key)"],
    );
}

#[test]
fn a_value_class_mangles_the_functions_it_is_in() {
    let view = View::of(
        r#"
package p
@JvmInline value class Id(val raw: Int)
class Use {
    fun parameter(a: Id) {}
    fun nullable(a: Id?) {}
    fun result(): Id = TODO()
    fun nullableResult(): Id? = null
    fun both(a: Id): Id = a
    fun mixed(a: Int, b: Id) {}
    fun Id.receiver() {}
    fun argument(a: List<Id>) {}
    fun near(a: Int): Int = a
    var property: Id = TODO()
    var Id.extension: Int
        get() = 1
        set(v) {}
    internal fun module(a: Id) {}
    internal val moduleProperty: Id get() = TODO()
    @JvmName("renamed") fun named(a: Id) {}
    suspend fun waiting(a: Id): Id = a
    suspend fun waitingResult(): Id = TODO()
    @JvmOverloads fun overloaded(a: Int, b: Id = Id(1)) {}
}
"#,
    );
    view.assert_members(
        "Use",
        &[
            "private int property",
            "public Use()",
            "public final void parameter-Bj0nuMk(int)",
            "public final void nullable-pxhKWrE(Id)",
            "public final int result-wp5_61Y()",
            "public final Id nullableResult-mkVmS3g()",
            "public final int both-bRoJt-A(int)",
            "public final void mixed-z_-rXxE(int, int)",
            "public final void receiver-Bj0nuMk(int)",
            "public final void argument(java.util.List<Id>)",
            "public final int near(int)",
            "public final int getProperty-wp5_61Y()",
            "public final void setProperty-Bj0nuMk(int)",
            "public final int getExtension-Bj0nuMk(int)",
            "public final void setExtension-TZXHKws(int, int)",
            "public final void module-Bj0nuMk$main(int)",
            "public final int getModuleProperty-wp5_61Y$main()",
            "public final void renamed(int)",
            "public final Object waiting-vu5vDuQ(int, kotlin.coroutines.Continuation<? super Id>)",
            "public final Object waitingResult-3m3XUxs(kotlin.coroutines.Continuation<? super Id>)",
            "public final void overloaded-z_-rXxE(int, int)",
            "public final void overloaded(int)",
        ],
    );
}

#[test]
fn a_hash_names_the_class_and_not_what_it_wraps() {
    let view = View::of(
        "
package p
@JvmInline value class First(val raw: Int)
@JvmInline value class Second(val raw: Int)
@JvmInline value class Listed<T>(val raw: List<T>)
class Use {
    fun f(a: First) {}
    fun f(a: Second) {}
    fun generic(a: Listed<Number>) {}
    fun genericOther(a: Listed<String>?) {}
    fun three(a: First, b: Int, c: Second?) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void f-pBEZErg(int)",
            "public final void f-gwq2Ob4(int)",
            "public final void generic-LNwLIGg(java.util.List<? extends Number>)",
            "public final void genericOther-JH0f7GQ(java.util.List<String>)",
            "public final void three-W0mwbQI(int, int, Second)",
        ],
    );
}

#[test]
fn a_type_parameter_mangles_by_its_bound() {
    let view = View::of(
        "
package p
@JvmInline value class Id(val raw: Int)
interface Named
class Use<T : Id, U : T> {
    fun <V : Id> own(x: V) {}
    fun outer(x: T) {}
    fun chained(x: U) {}
    fun <V : Id?> nullableBound(x: V) {}
    fun nullableUse(x: T?) {}
    fun result(): T = TODO()
    fun argument(x: List<T>) {}
    fun <V : Number> near(x: V) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final <V extends Id> void own-Bj0nuMk(V)",
            "public final void outer-Bj0nuMk(T)",
            "public final void chained-Bj0nuMk(U)",
            "public final <V extends Id> void nullableBound-pxhKWrE(V)",
            "public final void nullableUse-pxhKWrE(T)",
            "public final T result-wp5_61Y()",
            "public final void argument(java.util.List<? extends T>)",
            "public final <V extends Number> void near(V)",
        ],
    );
}

#[test]
fn an_alias_of_a_value_class_mangles_like_it() {
    let view = View::of(
        "
package p
@JvmInline value class Id(val raw: Int)
typealias Key = Id
typealias MaybeKey = Id?
class Use {
    fun f(a: Key): Key = a
    fun direct(a: Id): Id = a
    fun nullable(a: MaybeKey) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final int f-bRoJt-A(int)",
            "public final int direct-bRoJt-A(int)",
            "public final void nullable-pxhKWrE(Id)",
        ],
    );
}

#[test]
fn a_result_mangles_as_a_result_type_or_beside_another_class() {
    let view = View::among(
        &[STDLIB],
        "
package p
@JvmInline value class Id(val raw: Int)
class Use {
    fun parameter(a: Result<Int>) {}
    fun result(): Result<Int> = TODO()
    fun beside(a: Result<Int>, b: Id) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void parameter(Object)",
            "public final Object result-d1pmJ48()",
            "public final void beside-1U5rEbQ(Object, int)",
        ],
    );
}

#[test]
fn an_unsigned_vararg_is_an_unsigned_array() {
    let view = View::among(
        &[STDLIB],
        "
package p
class Use {
    fun single(a: UInt): UInt = a
    fun many(vararg a: UInt) {}
    fun array(a: UIntArray) {}
    fun longs(vararg a: ULong, b: UInt) {}
    fun small(a: UByte, b: UShort) {}
    constructor(vararg x: UInt, y: String)
    constructor(x: Int)
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public final int single-IKrLr70(int)",
            "public final void many--ajY-9A(int...)",
            "public final void array--ajY-9A(int[])",
            "public final void longs-b3Ox6Ds(long[], int)",
            "public final void small-Dt2v30s(byte, short)",
            "private Use(int[], String)",
            "public Use(int)",
        ],
    );
}

/// No Java can call it.
#[test]
fn a_private_member_keeps_its_source_name() {
    let view = View::of(
        "
package p
@JvmInline value class Id(val raw: Int)
class Use {
    private fun own() {}
    fun near(a: Id) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "private final void own()",
            "public final void near-Bj0nuMk(int)",
        ],
    );
}

/// Java can write no name with a dash, so the static copy of an override,
/// `name-impl`, is left out.
#[test]
fn a_value_classs_methods_take_the_value() {
    let view = View::of(
        "
package p
interface Named { fun name(): Int = 1 }
@JvmInline value class Id(val raw: Int) : Named {
    override fun name(): Int = raw
    fun plain(x: Int): Int = x
    fun mangled(x: Id): Id = x
    val property: Int get() = 1
    val valueProperty: Id get() = this
    fun String.extension() {}
    internal fun module() {}
    fun <T> generic(x: T) {}
    suspend fun waiting() {}
    companion object {
        @JvmStatic fun shared() {}
        const val LIMIT: Int = 1
    }
}
",
    );
    view.assert_members(
        "Id",
        &[
            "private final int raw",
            "public static final Id.Companion Companion",
            "public static final int LIMIT",
            "public final int getRaw()",
            "public int name()",
            "public static final int plain-impl(int, int)",
            "public static final int mangled-bRoJt-A(int, int)",
            "public static final int getProperty-impl(int)",
            "public static final int getValueProperty-wp5_61Y(int)",
            "public static final void extension-impl(int, String)",
            "public static final void module-impl$main(int)",
            "public static final <T> void generic-impl(int, T)",
            "public static final Object waiting-impl(int, kotlin.coroutines.Continuation<? super kotlin.Unit>)",
            "private Id(int)",
            "public static final void shared()",
        ],
    );
}

/// The class file erases the types of the private constructors, which have no
/// generic signature.
#[test]
fn a_generic_value_classs_methods_take_what_it_wraps() {
    let view = View::of(
        "
package p
@JvmInline value class Listed<T>(val raw: List<T>) {
    fun first(x: T): T = x
    fun <U> second(x: U) {}
}
@JvmInline value class Bare<T>(val raw: T) { fun f(x: T): T = x }
",
    );
    view.assert_members(
        "Listed",
        &[
            "private final java.util.List<T> raw",
            "public final java.util.List<T> getRaw()",
            "public static final T first-impl(java.util.List<? extends T>, T)",
            "public static final <U> void second-impl(java.util.List<? extends T>, U)",
            "private Listed(java.util.List<? extends T>)",
        ],
    );
    view.assert_members(
        "Bare",
        &[
            "private final T raw",
            "public final T getRaw()",
            "public static final T f-impl(Object, T)",
            "private Bare(T)",
        ],
    );
}

#[test]
fn a_value_class_shows_its_value_by_its_visibility() {
    let view = View::of(
        "
package p
@JvmInline value class Public(val raw: Int)
@JvmInline value class Private(private val raw: Int)
@JvmInline value class Internal(internal val raw: Int)
@JvmInline value class Nested(val raw: Public)
",
    );
    view.assert_members(
        "Public",
        &[
            "private final int raw",
            "public final int getRaw()",
            "private Public(int)",
        ],
    );
    view.assert_members(
        "Private",
        &["private final int raw", "private Private(int)"],
    );
    view.assert_members(
        "Internal",
        &["private final int raw", "private Internal(int)"],
    );
    view.assert_members(
        "Nested",
        &[
            "private final int raw",
            "public final int getRaw-UwLu3X0()",
            "private Nested(int)",
        ],
    );
}

#[test]
fn a_nullable_type_parameter_is_what_its_bound_names() {
    let view = View::among(
        &["
package other
open class Token
"],
        "
package p
import other.Token
@JvmInline value class NullableImported<T : Token>(val value: T?)
@JvmInline value class NullableChain<T : U, U : Token>(val value: T?)
@JvmInline value class NullableUnbounded<T : U, U>(val value: T?)
@JvmInline value class NonNullImported<T : Token>(val value: T)
@JvmInline value class NonNullNumber<T : Int>(val value: T)
@JvmInline value class NullableNumber<T : Int>(val value: T?)
class Use {
    fun nullable(a: NullableImported<Token>, b: NullableChain<Token, Token>, c: NullableUnbounded<Int, Int>) {}
    fun nonNull(a: NonNullImported<Token>, b: NonNullImported<Token>?) {}
    fun numbers(a: NonNullNumber<Int>, b: NullableNumber<Int>, c: NonNullNumber<Int>?) {}
    fun boxed(a: NullableImported<Token>?, b: NullableUnbounded<Int, Int>?) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void nullable-1_WBJ1s(other.Token, other.Token, Integer)",
            "public final void nonNull-R7zI8-g(other.Token, other.Token)",
            "public final void numbers-pPaEX6U(int, Integer, NonNullNumber<Integer>)",
            "public final void boxed-jUwwUlM(NullableImported<other.Token>, NullableUnbounded<Integer, Integer>)",
        ],
    );
}
