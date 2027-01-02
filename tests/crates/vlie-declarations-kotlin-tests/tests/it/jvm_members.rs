// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The methods and fields that Kotlin functions and properties are for Java.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::View;

#[test]
fn a_function_has_kotlins_modality_and_visibility() {
    let view = View::of(
        "
package p
abstract class A {
    fun plain() {}
    open fun opened() {}
    abstract fun bare()
    final fun sealed() {}
    protected fun family() {}
    protected open fun openFamily() {}
    internal fun module() {}
    private fun own() {}
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final void plain()",
            "public void opened()",
            "public abstract void bare()",
            "public final void sealed()",
            "protected final void family()",
            "protected void openFamily()",
            "public final void module$main()",
            "private final void own()",
        ],
    );
}

#[test]
fn an_override_stays_open_unless_it_is_final() {
    let view = View::of(
        "
package p
abstract class A { open fun f() {}; open fun g() {}; abstract fun h(); open fun i() {} }
abstract class B : A() {
    override fun f() {}
    final override fun g() {}
    override fun h() {}
    abstract override fun i()
}
class C : B() { override fun f() {}; override fun i() {} }
",
    );
    view.assert_members(
        "B",
        &[
            "public B()",
            "public void f()",
            "public final void g()",
            "public void h()",
            "public abstract void i()",
        ],
    );
    view.assert_members("C", &["public C()", "public void f()", "public void i()"]);
}

#[test]
fn jvm_overloads_copies_are_final_beside_an_open_function() {
    let view = View::of(
        "
package p
open class A {
    @JvmOverloads open fun opened(a: Int = 1) {}
    @JvmOverloads fun closed(a: Int = 1, b: List<Number> = TODO()): List<Number> = b
    @JvmOverloads protected fun family(a: Int = 1) {}
    @JvmOverloads internal fun module(a: Int = 1) {}
    @JvmOverloads fun middle(a: Int, b: Int = 1, c: Int, d: Int = 2) {}
    @JvmOverloads fun nothing(a: Int) {}
    fun none(a: Int = 1) {}
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public void opened(int)",
            "public final java.util.List<Number> closed(int, java.util.List<? extends Number>)",
            "protected final void family(int)",
            "public final void module$main(int)",
            "public final void middle(int, int, int, int)",
            "public final void nothing(int)",
            "public final void none(int)",
            "public final void opened()",
            "public final java.util.List<Number> closed(int)",
            "public final java.util.List<Number> closed()",
            "protected final void family()",
            "public final void module$main()",
            "public final void middle(int, int, int)",
            "public final void middle(int, int)",
        ],
    );
}

#[test]
fn jvm_overloads_keeps_the_receiver_and_the_contexts() {
    let view = View::of(
        "
package p
class A {
    @JvmOverloads fun String.extended(a: Int = 1) {}
    @JvmOverloads context(c: Long) fun contextual(a: Int = 1) {}
    @JvmOverloads suspend fun waiting(a: Int = 1): Int = a
    @JvmOverloads fun trailing(a: Int = 1, vararg b: Int) {}
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final void extended(String, int)",
            "public final void contextual(long, int)",
            "public final Object waiting(int, kotlin.coroutines.Continuation<? super Integer>)",
            "public final void trailing(int, int...)",
            "public final void extended(String)",
            "public final void contextual(long)",
            "public final Object waiting(kotlin.coroutines.Continuation<? super Integer>)",
            "public final void trailing(int...)",
        ],
    );
}

#[test]
fn a_property_has_accessors_of_its_modality() {
    let view = View::of(
        "
package p
abstract class A {
    val read: Int = 1
    var both: Int = 1
    open val opened: Int = 1
    open var openBoth: Int = 1
    abstract val bare: Int
    abstract var bareBoth: Int
    protected var family: Int = 1
    internal var module: Int = 1
    private var own: Int = 1
    protected abstract var bareFamily: Int
}
",
    );
    view.assert_members(
        "A",
        &[
            "private final int read",
            "private int both",
            "private final int opened",
            "private int openBoth",
            "private int family",
            "private int module",
            "private int own",
            "public A()",
            "public final int getRead()",
            "public final int getBoth()",
            "public final void setBoth(int)",
            "public int getOpened()",
            "public int getOpenBoth()",
            "public void setOpenBoth(int)",
            "public abstract int getBare()",
            "public abstract int getBareBoth()",
            "public abstract void setBareBoth(int)",
            "protected final int getFamily()",
            "protected final void setFamily(int)",
            "public final int getModule$main()",
            "public final void setModule$main(int)",
            "protected abstract int getBareFamily()",
            "protected abstract void setBareFamily(int)",
        ],
    );
}

#[test]
fn a_setter_has_its_own_visibility() {
    let view = View::of(
        "
package p
class A {
    var privateSet: Int = 1
        private set
    var protectedSet: Int = 1
        protected set
    var internalSet: Int = 1
        internal set
    internal var module: Int = 1
        private set
}
",
    );
    view.assert_members(
        "A",
        &[
            "private int privateSet",
            "private int protectedSet",
            "private int internalSet",
            "private int module",
            "public A()",
            "public final int getPrivateSet()",
            "public final int getProtectedSet()",
            "protected final void setProtectedSet(int)",
            "public final int getInternalSet()",
            "public final void setInternalSet$main(int)",
            "public final int getModule$main()",
        ],
    );
}

#[test]
fn a_property_has_a_field_only_when_something_is_stored() {
    let view = View::of(
        "
package p
class A {
    val stored: Int = 1
    val computed: Int get() = 1
    var computedBoth: Int
        get() = 1
        set(v) {}
    var half: Int = 1
        get() = field
    val late: Int
    init { late = 1 }
    val Int.extension: Int get() = 1
}
",
    );
    view.assert_members(
        "A",
        &[
            "private final int stored",
            "private int half",
            "private final int late",
            "public A()",
            "public final int getStored()",
            "public final int getComputed()",
            "public final int getComputedBoth()",
            "public final void setComputedBoth(int)",
            "public final int getHalf()",
            "public final void setHalf(int)",
            "public final int getLate()",
            "public final int getExtension(int)",
        ],
    );
}

#[test]
fn a_java_field_has_no_accessors() {
    let view = View::of(
        "
package p
open class A {
    @JvmField val read: Int = 1
    @JvmField var both: Int = 1
    @JvmField protected var family: Int = 1
    @JvmField internal var module: Int = 1
    @JvmField val list: List<Number> = TODO()
    val near: Int = 1
}
",
    );
    view.assert_members(
        "A",
        &[
            "public final int read",
            "public int both",
            "protected int family",
            "public int module",
            "public final java.util.List<Number> list",
            "private final int near",
            "public A()",
            "public final int getNear()",
        ],
    );
}

#[test]
fn an_extension_takes_its_receiver_first() {
    let view = View::of(
        "
package p
class A {
    fun String.f(x: Int) {}
    fun Int.g() {}
    var String.p: Int
        get() = 1
        set(v) {}
    context(a: String) fun contextual(b: Int) {}
    context(a: String, c: Long) fun Int.all(b: Int) {}
    context(a: String) val Int.q: Int get() = 1
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final void f(String, int)",
            "public final void g(int)",
            "public final int getP(String)",
            "public final void setP(String, int)",
            "public final void contextual(String, int)",
            "public final void all(String, long, int, int)",
            "public final int getQ(String, int)",
        ],
    );
}

#[test]
fn a_type_parameter_of_a_property_is_its_accessors() {
    let view = View::of(
        "
package p
class A {
    val <T : Comparable<T>> T.largest: T get() = this
    var <T : Number> List<T>.total: Int
        get() = 1
        set(v) {}
    fun <T : Comparable<T>> compare(x: T) {}
    fun <T> both(x: T) where T : CharSequence, T : Comparable<T> {}
    fun <T, U : T> chained(x: U): T = x
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final <T extends Comparable<? super T>> T getLargest(T)",
            "public final <T extends Number> int getTotal(java.util.List<? extends T>)",
            "public final <T extends Number> void setTotal(java.util.List<? extends T>, int)",
            "public final <T extends Comparable<? super T>> void compare(T)",
            "public final <T extends CharSequence & Comparable<? super T>> void both(T)",
            "public final <T, U extends T> T chained(U)",
        ],
    );
}

#[test]
fn an_interfaces_bodies_are_default_methods() {
    let view = View::of(
        "
package p
interface I {
    fun bare()
    fun body() {}
    private fun own() {}
    val read: Int
    val computed: Int get() = 1
    var both: Int
    var computedBoth: Int
        get() = 1
        set(v) {}
    var halfComputed: Int
        get() = 1
        set(v) { }
    suspend fun waiting(x: Int) {}
}
fun interface Single { fun run(x: Int): String }
",
    );
    view.assert_members(
        "I",
        &[
            "public abstract void bare()",
            "public default void body()",
            "private void own()",
            "public abstract int getRead()",
            "public default int getComputed()",
            "public abstract int getBoth()",
            "public abstract void setBoth(int)",
            "public default int getComputedBoth()",
            "public default void setComputedBoth(int)",
            "public default int getHalfComputed()",
            "public default void setHalfComputed(int)",
            "public default Object waiting(int, kotlin.coroutines.Continuation<? super kotlin.Unit>)",
        ],
    );
    view.assert_members("Single", &["public abstract String run(int)"]);
}

#[test]
fn jvm_default_disable_leaves_an_interface_abstract() {
    let view = View::compiled(
        &[],
        "src/Sample.kt",
        "
package p
interface I {
    fun bare()
    fun body() {}
    val computed: Int get() = 1
    var both: Int
    private fun own() {}
    suspend fun waiting(x: Int) {}
}
interface J<T> : I { override fun bare() {}; fun generic(x: T): T = x }
",
        &["-module-name=main", "-jvm-default=disable"],
    );
    view.assert_members(
        "I",
        &[
            "public abstract void bare()",
            "public abstract void body()",
            "public abstract int getComputed()",
            "public abstract int getBoth()",
            "public abstract void setBoth(int)",
            "public abstract Object waiting(int, kotlin.coroutines.Continuation<? super kotlin.Unit>)",
        ],
    );
    view.assert_members(
        "J",
        &[
            "public abstract void bare()",
            "public abstract T generic(T)",
        ],
    );
}

#[test]
fn jvm_default_keeps_bodies_without_compatibility() {
    let view = View::compiled(
        &[],
        "src/Sample.kt",
        "
package p
interface I { fun bare(); fun body() {}; val computed: Int get() = 1 }
",
        &["-module-name=main", "-jvm-default=no-compatibility"],
    );
    view.assert_members(
        "I",
        &[
            "public abstract void bare()",
            "public default void body()",
            "public default int getComputed()",
        ],
    );
}

/// On a property it is the field's.
#[test]
fn jvm_synthetic_hides_what_it_is_written_on() {
    let view = View::of(
        "
package p
class A {
    @JvmSynthetic fun function() {}
    @JvmSynthetic val field: Int = 1
    @JvmSynthetic var bothField: Int = 1
    @get:JvmSynthetic var noGetter: Int = 1
    @set:JvmSynthetic var noSetter: Int = 1
    val written: Int @JvmSynthetic get() = 1
    @field:JvmSynthetic val targeted: Int = 1
    @JvmSynthetic @JvmField val javaField: Int = 1
    fun near() {}
}
",
    );
    view.assert_members(
        "A",
        &[
            "private int noGetter",
            "private int noSetter",
            "public A()",
            "public final int getField()",
            "public final int getBothField()",
            "public final void setBothField(int)",
            "public final void setNoGetter(int)",
            "public final int getNoSetter()",
            "public final int getTargeted()",
            "public final void near()",
        ],
    );
}

/// A field is no method and stays, and so does a level below `HIDDEN`.
#[test]
fn a_member_deprecated_as_hidden_is_not_there() {
    let view = View::of(
        r#"
package p
class A {
    @Deprecated("", level = DeprecationLevel.HIDDEN) fun named() {}
    @Deprecated("", ReplaceWith(""), DeprecationLevel.HIDDEN) fun positional() {}
    @Deprecated("", level = kotlin.DeprecationLevel.HIDDEN) fun qualified() {}
    @Deprecated("", level = DeprecationLevel.ERROR) fun error() {}
    @Deprecated("") fun warning() {}
    @Deprecated("", level = DeprecationLevel.HIDDEN) var both: Int = 1
    @get:Deprecated("", level = DeprecationLevel.HIDDEN) var noGetter: Int = 1
    @set:Deprecated("", level = DeprecationLevel.HIDDEN) var noSetter: Int = 1
    @Deprecated("", level = DeprecationLevel.HIDDEN) @JvmField val field: Int = 1
}
"#,
    );
    view.assert_members(
        "A",
        &[
            "private int both",
            "private int noGetter",
            "private int noSetter",
            "public final int field",
            "public A()",
            "public final void error()",
            "public final void warning()",
            "public final void setNoGetter(int)",
            "public final int getNoSetter()",
        ],
    );
}

/// Only an inlined call knows the type.
#[test]
fn a_reified_type_parameter_hides_the_function() {
    let view = View::of(
        "
package p
class A {
    inline fun <reified T> reified() {}
    inline fun <reified T, U> mixed(x: U) {}
    inline fun <T> inlined() {}
    inline fun plain() {}
    inline var <reified T> T.property: Int
        get() = 1
        set(v) {}
    inline val <T> T.near: Int get() = 1
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final <T> void inlined()",
            "public final void plain()",
            "public final <T> int getNear(T)",
        ],
    );
}

#[test]
fn throws_reads_every_way_to_write_the_classes() {
    let view = View::of(
        "
package p
import java.io.IOException
class Failed : Exception()
typealias Failure = Failed
class A {
    @Throws(IOException::class) fun simple() {}
    @Throws(IOException::class, IllegalStateException::class) fun two() {}
    @Throws(java.io.IOException::class) fun qualified() {}
    @kotlin.jvm.Throws(IOException::class) fun qualifiedAnnotation() {}
    @Throws(exceptionClasses = [IOException::class]) fun named() {}
    @Throws(exceptionClasses = arrayOf(IOException::class)) fun array() {}
    @Throws(*arrayOf(IOException::class)) fun spread() {}
    @Throws(Failure::class) fun aliased() {}
    @Throws fun none() {}
    fun near() {}
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final void simple() throws java.io.IOException",
            "public final void two() throws java.io.IOException, IllegalStateException",
            "public final void qualified() throws java.io.IOException",
            "public final void qualifiedAnnotation() throws java.io.IOException",
            "public final void named() throws java.io.IOException",
            "public final void array() throws java.io.IOException",
            "public final void spread() throws java.io.IOException",
            "public final void aliased() throws Failed",
            "public final void none()",
            "public final void near()",
        ],
    );
}

#[test]
fn throws_on_an_accessor_is_that_accessors() {
    let view = View::of(
        "
package p
import java.io.IOException
class A {
    @get:Throws(IOException::class) var getter: Int = 1
    @set:Throws(IOException::class) var setter: Int = 1
    var written: Int
        @Throws(IOException::class) get() = 1
        set(v) {}
    @Throws(IOException::class) @JvmOverloads fun overloaded(x: Int = 1) {}
}
",
    );
    view.assert_members(
        "A",
        &[
            "private int getter",
            "private int setter",
            "public A()",
            "public final int getGetter() throws java.io.IOException",
            "public final void setGetter(int)",
            "public final int getSetter()",
            "public final void setSetter(int) throws java.io.IOException",
            "public final int getWritten() throws java.io.IOException",
            "public final void setWritten(int)",
            "public final void overloaded(int) throws java.io.IOException",
            "public final void overloaded() throws java.io.IOException",
        ],
    );
}

#[test]
fn a_suspend_function_takes_a_continuation_and_returns_an_object() {
    let view = View::of(
        "
package p
class A {
    suspend fun unit() {}
    suspend fun writtenUnit(): Unit {}
    suspend fun int(): Int = 1
    suspend fun nullable(): Int? = null
    suspend fun nullableUnit(): Unit? = null
    suspend fun list(x: Int): List<Number> = TODO()
    suspend fun strings(): List<String> = TODO()
    suspend fun nothing(): Nothing = TODO()
    suspend fun nullableNothing(): Nothing? = TODO()
    suspend fun any(): Any? = TODO()
    suspend fun <T> generic(t: T): T = t
    suspend fun String.extension(x: Int) {}
    suspend fun trailing(vararg x: Int) {}
    suspend fun array(): Array<Int> = TODO()
    @JvmSuppressWildcards suspend fun suppressed(x: List<Number>): List<Number> = TODO()
    @JvmSuppressWildcards(false) suspend fun forced(): List<Number> = TODO()
}
",
    );
    view.assert_members(
        "A",
        &[
            "public A()",
            "public final Object unit(kotlin.coroutines.Continuation<? super kotlin.Unit>)",
            "public final Object writtenUnit(kotlin.coroutines.Continuation<? super kotlin.Unit>)",
            "public final Object int(kotlin.coroutines.Continuation<? super Integer>)",
            "public final Object nullable(kotlin.coroutines.Continuation<? super Integer>)",
            "public final Object nullableUnit(kotlin.coroutines.Continuation<? super kotlin.Unit>)",
            "public final Object list(int, kotlin.coroutines.Continuation<? super java.util.List<? extends Number>>)",
            "public final Object strings(kotlin.coroutines.Continuation<? super java.util.List<String>>)",
            "public final Object nothing(kotlin.coroutines.Continuation<?>)",
            "public final Object nullableNothing(kotlin.coroutines.Continuation)",
            "public final Object any(kotlin.coroutines.Continuation<Object>)",
            "public final <T> Object generic(T, kotlin.coroutines.Continuation<? super T>)",
            "public final Object extension(String, int, kotlin.coroutines.Continuation<? super kotlin.Unit>)",
            "public final Object trailing(int[], kotlin.coroutines.Continuation<? super kotlin.Unit>)",
            "public final Object array(kotlin.coroutines.Continuation<? super Integer[]>)",
            "public final Object suppressed(java.util.List<Number>, kotlin.coroutines.Continuation<java.util.List<Number>>)",
            "public final Object forced(kotlin.coroutines.Continuation<? super java.util.List<? extends Number>>)",
        ],
    );
}

#[test]
fn a_jvm_name_replaces_the_methods_name() {
    let view = View::of(
        r#"
package p
class A {
    @JvmName("renamed") fun original() {}
    @JvmName("moduleRenamed") internal fun module() {}
    @get:JvmName("fetch") @set:JvmName("store") var both: Int = 1
    var written: Int
        @JvmName("readIt") get() = 1
        @JvmName("writeIt") set(v) {}
    @get:JvmName("onlyGetter") var half: Int = 1
}
"#,
    );
    view.assert_members(
        "A",
        &[
            "private int both",
            "private int half",
            "public A()",
            "public final void renamed()",
            "public final void moduleRenamed()",
            "public final int fetch()",
            "public final void store(int)",
            "public final int readIt()",
            "public final void writeIt(int)",
            "public final int onlyGetter()",
            "public final void setHalf(int)",
        ],
    );
}

#[test]
fn accessor_names_follow_the_propertys_spelling() {
    let view = View::of(
        "
package p
class A {
    val name: Int = 1
    val isOpen: Boolean = true
    var isShut: Boolean = true
    val island: Int = 1
    val is_a: Int = 1
    val `is`: Int = 1
    val x: Int = 1
    val URL: Int = 1
    val éa: Int = 1
    val isß: Int = 1
    val IsUp: Int = 1
    val `strange name`: Int = 1
}
",
    );
    view.assert_members(
        "A",
        &[
            "private final int name",
            "private final boolean isOpen",
            "private boolean isShut",
            "private final int island",
            "private final int is_a",
            "private final int is",
            "private final int x",
            "private final int URL",
            "private final int éa",
            "private final int isß",
            "private final int IsUp",
            "private final int strange name",
            "public A()",
            "public final int getName()",
            "public final boolean isOpen()",
            "public final boolean isShut()",
            "public final void setShut(boolean)",
            "public final int getIsland()",
            "public final int is_a()",
            "public final int getIs()",
            "public final int getX()",
            "public final int getURL()",
            "public final int getéa()",
            "public final int isß()",
            "public final int getIsUp()",
            "public final int getStrange name()",
        ],
    );
}

#[test]
fn an_internal_member_carries_its_module() {
    let view = View::of(
        "
package p
open class A {
    internal fun f() {}
    internal val p: Int = 1
    internal var v: Int = 1
    var s: Int = 1
        internal set
    @PublishedApi internal fun published() {}
    @PublishedApi internal val publishedProperty: Int = 1
    fun near() {}
}
",
    );
    view.assert_members(
        "A",
        &[
            "private final int p",
            "private int v",
            "private int s",
            "private final int publishedProperty",
            "public A()",
            "public final void f$main()",
            "public final int getP$main()",
            "public final int getV$main()",
            "public final void setV$main(int)",
            "public final int getS()",
            "public final void setS$main(int)",
            "public final void published()",
            "public final int getPublishedProperty()",
            "public final void near()",
        ],
    );
}

#[test]
fn a_reads_an_unwritten_override_visibility_from_its_supertype() {
    let view = View::of(
        "
package p
open class A {
    protected open fun f() {}
    protected open var p: Int = 1
    internal open fun m() {}
    open fun near() {}
}
class B : A() {
    override fun f() {}
    override var p: Int = 2
    override fun m() {}
    override fun near() {}
}
class C : A() { public override fun f() {}; public override var p: Int = 2 }
",
    );
    view.assert_members(
        "B",
        &[
            "private int p",
            "public B()",
            "protected void f()",
            "protected int getP()",
            "protected void setP(int)",
            "public void m$main()",
            "public void near()",
        ],
    );
    view.assert_members(
        "C",
        &[
            "private int p",
            "public C()",
            "public void f()",
            "public int getP()",
            "public void setP(int)",
        ],
    );
}
