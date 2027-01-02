// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which constructors, constants and generated members a Kotlin class has for
//! Java, as kotlinc's class files show them.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::{STDLIB, View};

#[test]
fn a_class_with_no_written_constructor_keeps_the_implicit_one() {
    let view = View::of(
        "
package p
class Plain
open class Open
abstract class Abstract
",
    );
    view.assert_members("Plain", &["public Plain()"]);
    view.assert_members("Open", &["public Open()"]);
    view.assert_members("Abstract", &["public Abstract()"]);
}

/// Java would read a class with no constructor as having the public default
/// one.
#[test]
fn an_object_has_a_private_constructor_and_its_instance() {
    let view = View::of(
        "
package p
object Single
data object Data
private object Hidden
internal object Inner
",
    );
    view.assert_members(
        "Single",
        &["public static final Single INSTANCE", "private Single()"],
    );
    view.assert_members(
        "Data",
        &["public static final Data INSTANCE", "private Data()"],
    );
    view.assert_members(
        "Hidden",
        &["public static final Hidden INSTANCE", "private Hidden()"],
    );
    view.assert_members(
        "Inner",
        &["public static final Inner INSTANCE", "private Inner()"],
    );
}

#[test]
fn a_companion_has_a_private_constructor() {
    let view = View::of(
        "
package p
class Owner { companion object }
class Named { companion object Factory { fun make() {} } }
",
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "public Owner()",
        ],
    );
    view.assert_members("Owner.Companion", &["private Companion()"]);
    view.assert_members(
        "Named",
        &[
            "public static final Named.Factory Factory",
            "public Named()",
        ],
    );
    view.assert_members(
        "Named.Factory",
        &["private Factory()", "public final void make()"],
    );
}

#[test]
fn an_objects_members_split_into_static_fields_and_instance_methods() {
    let view = View::of(
        r#"
package p
object Registry {
    const val LIMIT: Int = 1
    private const val SECRET: Int = 2
    @JvmField val name: String = "n"
    @JvmField internal val id: Int = 3
    val plain: String = "p"
    private val own: Int = 4
    val computed: Int get() = 5
    lateinit var late: String
    fun instance() {}
    internal fun scoped() {}
    @JvmStatic fun shared() {}
    @JvmStatic var level: Int = 6
    @JvmStatic var guarded: Int = 7
        private set
}
"#,
    );
    view.assert_members(
        "Registry",
        &[
            "public static final Registry INSTANCE",
            "public static final int LIMIT",
            "private static final int SECRET",
            "public static final String name",
            "public static final int id",
            "private static final String plain",
            "private static final int own",
            "public static String late",
            "private static int level",
            "private static int guarded",
            "private Registry()",
            "public final String getPlain()",
            "public final int getComputed()",
            "public final String getLate()",
            "public final void setLate(String)",
            "public final void instance()",
            "public final void scoped$main()",
            "public static final void shared()",
            "public static final int getLevel()",
            "public static final void setLevel(int)",
            "public static final int getGuarded()",
        ],
    );
}

#[test]
fn a_sealed_class_has_private_constructors_alone() {
    let view = View::of(
        "
package p
sealed class Bare
sealed class Primary(val x: Int)
sealed class Protected protected constructor(x: Int)
sealed class Secondary {
    constructor(x: Int)
    private constructor(x: String)
}
sealed interface Contract
abstract class Near(x: Int)
",
    );
    view.assert_members("Bare", &["private Bare()"]);
    view.assert_members(
        "Primary",
        &[
            "private final int x",
            "private Primary(int)",
            "public final int getX()",
        ],
    );
    view.assert_members("Protected", &["private Protected(int)"]);
    view.assert_members(
        "Secondary",
        &["private Secondary(int)", "private Secondary(String)"],
    );
    view.assert_members("Contract", &[]);
    view.assert_members("Near", &["public Near(int)"]);
}

/// The entries come from a getter with no field of their own beside it.
#[test]
fn an_enum_has_private_constructors_and_plain_static_lookups() {
    let view = View::of(
        "
package p
enum class Plain { A, B }
enum class Carrying(val n: Int) {
    X(1);
    constructor(s: String) : this(2)
}
",
    );
    view.assert_members(
        "Plain",
        &[
            "public static final Plain A",
            "public static final Plain B",
            "private Plain()",
            "public static Plain[] values()",
            "public static Plain valueOf(String)",
            "public static kotlin.enums.EnumEntries<Plain> getEntries()",
        ],
    );
    view.assert_members(
        "Carrying",
        &[
            "private final int n",
            "public static final Carrying X",
            "private Carrying(int)",
            "public final int getN()",
            "private Carrying(String)",
            "public static Carrying[] values()",
            "public static Carrying valueOf(String)",
            "public static kotlin.enums.EnumEntries<Carrying> getEntries()",
        ],
    );
}

#[test]
fn an_enum_of_its_own_companion_forwards_statics() {
    let view = View::of(
        "
package p
enum class Level(val n: Int) {
    LOW(1);
    companion object {
        const val DEFAULT: Int = 1
        val plain: Int = 2
        @JvmStatic fun of(): Level = LOW
    }
}
",
    );
    view.assert_members(
        "Level",
        &[
            "private final int n",
            "public static final Level.Companion Companion",
            "public static final int DEFAULT",
            "private static final int plain",
            "public static final Level LOW",
            "private Level(int)",
            "public final int getN()",
            "public static Level[] values()",
            "public static Level valueOf(String)",
            "public static kotlin.enums.EnumEntries<Level> getEntries()",
            "public static final Level of()",
        ],
    );
    view.assert_members(
        "Level.Companion",
        &[
            "private Companion()",
            "public final int getPlain()",
            "public final Level of()",
        ],
    );
}

#[test]
fn a_constructor_keeps_its_visibility() {
    let view = View::of(
        "
package p
class Private private constructor()
open class Protected protected constructor(val a: Int)
class Internal internal constructor(val a: Int)
class Secondaries {
    constructor(a: Int)
    internal constructor(s: String)
    private constructor(l: Long)
    protected constructor(c: Char)
}
",
    );
    view.assert_members("Private", &["private Private()"]);
    view.assert_members(
        "Protected",
        &[
            "private final int a",
            "protected Protected(int)",
            "public final int getA()",
        ],
    );
    view.assert_members(
        "Internal",
        &[
            "private final int a",
            "public Internal(int)",
            "public final int getA()",
        ],
    );
    view.assert_members(
        "Secondaries",
        &[
            "public Secondaries(int)",
            "public Secondaries(String)",
            "private Secondaries(long)",
            "protected Secondaries(char)",
        ],
    );
}

#[test]
fn all_defaulted_parameters_add_a_parameterless_constructor() {
    let view = View::of(
        r#"
package p
class Both(val a: Int = 1, val b: String = "")
open class Open(val a: Int = 1)
abstract class Abstract(val a: Int = 1)
open class Protected protected constructor(val a: Int = 1)
class Internal internal constructor(val a: Int = 1)
class Trailing(val a: Int, val b: Int = 1)
class Vararg(vararg val a: Int)
"#,
    );
    view.assert_members(
        "Both",
        &[
            "private final int a",
            "private final String b",
            "public Both(int, String)",
            "public final int getA()",
            "public final String getB()",
            "public Both()",
        ],
    );
    view.assert_members(
        "Open",
        &[
            "private final int a",
            "public Open(int)",
            "public final int getA()",
            "public Open()",
        ],
    );
    view.assert_members(
        "Abstract",
        &[
            "private final int a",
            "public Abstract(int)",
            "public final int getA()",
            "public Abstract()",
        ],
    );
    view.assert_members(
        "Protected",
        &[
            "private final int a",
            "protected Protected(int)",
            "public final int getA()",
            "protected Protected()",
        ],
    );
    view.assert_members(
        "Internal",
        &[
            "private final int a",
            "public Internal(int)",
            "public final int getA()",
            "public Internal()",
        ],
    );
    view.assert_members(
        "Trailing",
        &[
            "private final int a",
            "private final int b",
            "public Trailing(int, int)",
            "public final int getA()",
            "public final int getB()",
        ],
    );
    view.assert_members(
        "Vararg",
        &[
            "private final int[] a",
            "public Vararg(int...)",
            "public final int[] getA()",
        ],
    );
}

#[test]
fn a_parameterless_constructor_is_added_only_where_none_can_clash() {
    let view = View::of(
        r#"
package p
class Private private constructor(val a: Int = 1)
class Written(val a: Int = 1) { constructor() : this(2) }
class SecondaryDefault(val a: Int) { constructor(b: String = "") : this(1) }
class Outer { inner class Inner(val a: Int = 1) }
enum class Level(val a: Int = 1) { LOW }
"#,
    );
    view.assert_members(
        "Private",
        &[
            "private final int a",
            "private Private(int)",
            "public final int getA()",
        ],
    );
    view.assert_members(
        "Written",
        &[
            "private final int a",
            "public Written(int)",
            "public final int getA()",
            "public Written()",
        ],
    );
    view.assert_members(
        "SecondaryDefault",
        &[
            "private final int a",
            "public SecondaryDefault(int)",
            "public final int getA()",
            "public SecondaryDefault(String)",
        ],
    );
    view.assert_members(
        "Level",
        &[
            "private final int a",
            "public static final Level LOW",
            "private Level(int)",
            "public final int getA()",
            "public static Level[] values()",
            "public static Level valueOf(String)",
            "public static kotlin.enums.EnumEntries<Level> getEntries()",
        ],
    );
}

#[test]
fn jvm_overloads_drops_defaulted_constructor_parameters_from_the_end() {
    let view = View::of(
        r#"
package p
class Three @JvmOverloads constructor(val a: Int = 1, val b: Int, vararg c: Int = intArrayOf(1))
class Secondary(val s: String) {
    @JvmOverloads protected constructor(a: Int, b: Long = 1L, c: Char = 'c') : this("")
}
class None @JvmOverloads constructor(val a: Int = 1)
"#,
    );
    view.assert_members(
        "Three",
        &[
            "private final int a",
            "private final int b",
            "public Three(int, int, int...)",
            "public final int getA()",
            "public final int getB()",
            "public Three(int, int)",
            "public Three(int)",
        ],
    );
    view.assert_members(
        "Secondary",
        &[
            "private final String s",
            "public Secondary(String)",
            "public final String getS()",
            "protected Secondary(int, long, char)",
            "protected Secondary(int, long)",
            "protected Secondary(int)",
        ],
    );
    view.assert_members(
        "None",
        &[
            "private final int a",
            "public None(int)",
            "public final int getA()",
            "public None()",
        ],
    );
}

#[test]
fn throws_on_a_constructor_reaches_the_added_ones() {
    let view = View::of(
        "
package p
class Simple @Throws(java.io.IOException::class) constructor(val a: Int = 1)
class Overloaded @JvmOverloads @Throws(java.io.IOException::class) constructor(a: Int, b: Int = 1)
class Near(val a: Int = 1)
",
    );
    view.assert_members(
        "Simple",
        &[
            "private final int a",
            "public Simple(int) throws java.io.IOException",
            "public final int getA()",
            "public Simple() throws java.io.IOException",
        ],
    );
    view.assert_members(
        "Overloaded",
        &[
            "public Overloaded(int, int) throws java.io.IOException",
            "public Overloaded(int) throws java.io.IOException",
        ],
    );
    view.assert_members(
        "Near",
        &[
            "private final int a",
            "public Near(int)",
            "public final int getA()",
            "public Near()",
        ],
    );
}

/// The JVM can't tell it by a hash in its name, so a synthetic one serves
/// callers.
#[test]
fn a_constructor_that_takes_a_value_class_is_private() {
    let view = View::of(
        "
package p
@JvmInline value class Id(val raw: Int)
class Direct(val id: Id)
class Listed(val ids: List<Id>)
class Nullable(val id: Id?)
class Overloads @JvmOverloads constructor(val a: Int, val id: Id = Id(1))
class AllDefaults(val id: Id = Id(1))
class Secondary { constructor(id: Id); constructor(raw: Long) }
abstract class Abstract(id: Id)
data class Data(val id: Id)
",
    );
    view.assert_members(
        "Direct",
        &[
            "private final int id",
            "private Direct(int)",
            "public final int getId-wp5_61Y()",
        ],
    );
    view.assert_members(
        "Listed",
        &[
            "private final java.util.List<Id> ids",
            "public Listed(java.util.List<Id>)",
            "public final java.util.List<Id> getIds()",
        ],
    );
    view.assert_members(
        "Nullable",
        &[
            "private final Id id",
            "private Nullable(Id)",
            "public final Id getId-mkVmS3g()",
        ],
    );
    view.assert_members(
        "Overloads",
        &[
            "private final int a",
            "private final int id",
            "private Overloads(int, int)",
            "public final int getA()",
            "public final int getId-wp5_61Y()",
            "public Overloads(int)",
        ],
    );
    view.assert_members(
        "AllDefaults",
        &[
            "private final int id",
            "private AllDefaults(int)",
            "public final int getId-wp5_61Y()",
            "public AllDefaults()",
        ],
    );
    view.assert_members(
        "Secondary",
        &["private Secondary(int)", "public Secondary(long)"],
    );
    view.assert_members("Abstract", &["private Abstract(int)"]);
    view.assert_members(
        "Data",
        &[
            "private final int id",
            "private Data(int)",
            "public final int getId-wp5_61Y()",
            "public final int component1-wp5_61Y()",
            "public final Data copy-Bj0nuMk(int)",
        ],
    );
}

#[test]
fn a_constructor_that_takes_a_result_stays_public() {
    let view = View::among(
        &[STDLIB],
        "
package p
class Holder(val outcome: Result<Int>)
class Unsigned(val n: UInt)
",
    );
    view.assert_members(
        "Holder",
        &[
            "private final Object outcome",
            "public Holder(Object)",
            "public final Object getOutcome-d1pmJ48()",
        ],
    );
    view.assert_members(
        "Unsigned",
        &[
            "private final int n",
            "private Unsigned(int)",
            "public final int getN-pVg5ArA()",
        ],
    );
}

#[test]
fn a_constructor_deprecated_as_hidden_is_no_constructor_for_java() {
    let view = View::of(
        r#"
package p
class Both {
    @Deprecated("", level = DeprecationLevel.HIDDEN) constructor(x: Int)
    constructor(x: String)
}
class ErrorLevel {
    @Deprecated("", level = DeprecationLevel.ERROR) constructor(x: Int)
}
"#,
    );
    view.assert_members("Both", &["public Both(String)"]);
    view.assert_members("ErrorLevel", &["public ErrorLevel(int)"]);
}

#[test]
fn a_data_class_has_components_of_its_properties_visibility() {
    let view = View::of(
        r#"
package p
data class Mixed(
    val open: Int,
    internal val module: Int,
    protected val family: Int,
    private val own: Int,
    @get:JvmName("renamed") val named: Int,
    @JvmField val field: Int,
    var written: String?,
)
"#,
    );
    view.assert_members(
        "Mixed",
        &[
            "private final int open",
            "private final int module",
            "private final int family",
            "private final int own",
            "private final int named",
            "public final int field",
            "private String written",
            "public Mixed(int, int, int, int, int, int, String)",
            "public final int getOpen()",
            "public final int getModule$main()",
            "protected final int getFamily()",
            "public final int renamed()",
            "public final String getWritten()",
            "public final void setWritten(String)",
            "public final int component1()",
            "public final int component2$main()",
            "protected final int component3()",
            "private final int component4()",
            "public final int component5()",
            "public final int component6()",
            "public final String component7()",
            "public final Mixed copy(int, int, int, int, int, int, String)",
        ],
    );
}

#[test]
fn copy_is_public_unless_the_class_asks_for_consistency() {
    let view = View::of(
        "
package p
data class Default private constructor(val a: Int)
@ConsistentCopyVisibility data class Private private constructor(val a: Int)
@ConsistentCopyVisibility data class Protected protected constructor(val a: Int)
@ConsistentCopyVisibility data class Internal internal constructor(val a: Int)
@ExposedCopyVisibility data class Exposed private constructor(val a: Int)
",
    );
    view.assert_members(
        "Default",
        &[
            "private final int a",
            "private Default(int)",
            "public final int getA()",
            "public final int component1()",
            "public final Default copy(int)",
        ],
    );
    view.assert_members(
        "Private",
        &[
            "private final int a",
            "private Private(int)",
            "public final int getA()",
            "public final int component1()",
            "private final Private copy(int)",
        ],
    );
    view.assert_members(
        "Protected",
        &[
            "private final int a",
            "protected Protected(int)",
            "public final int getA()",
            "public final int component1()",
            "protected final Protected copy(int)",
        ],
    );
    view.assert_members(
        "Internal",
        &[
            "private final int a",
            "public Internal(int)",
            "public final int getA()",
            "public final int component1()",
            "public final Internal copy$main(int)",
        ],
    );
    view.assert_members(
        "Exposed",
        &[
            "private final int a",
            "private Exposed(int)",
            "public final int getA()",
            "public final int component1()",
            "public final Exposed copy(int)",
        ],
    );
}

#[test]
fn a_data_classs_generated_members_mangle_like_written_ones() {
    let view = View::of(
        "
package p
@JvmInline value class Id(val raw: Int)
data class Row(val id: Id, val items: List<Number>)
",
    );
    view.assert_members(
        "Row",
        &[
            "private final int id",
            "private final java.util.List<Number> items",
            "private Row(int, java.util.List<? extends Number>)",
            "public final int getId-wp5_61Y()",
            "public final java.util.List<Number> getItems()",
            "public final int component1-wp5_61Y()",
            "public final java.util.List<Number> component2()",
            "public final Row copy-TZXHKws(int, java.util.List<? extends Number>)",
        ],
    );
}

#[test]
fn a_record_names_its_getters_after_its_components() {
    let view = View::of(
        "
package p
@JvmRecord data class Point(val x: Int, val isOk: Boolean, val items: List<Number>)
data class Near(val x: Int, val isOk: Boolean)
",
    );
    view.assert_members(
        "Point",
        &[
            "private final int x",
            "private final boolean isOk",
            "private final java.util.List<Number> items",
            "public Point(int, boolean, java.util.List<? extends Number>)",
            "public final int x()",
            "public final boolean isOk()",
            "public final java.util.List<Number> items()",
            "public final int component1()",
            "public final boolean component2()",
            "public final java.util.List<Number> component3()",
            "public final Point copy(int, boolean, java.util.List<? extends Number>)",
        ],
    );
    view.assert_members(
        "Near",
        &[
            "private final int x",
            "private final boolean isOk",
            "public Near(int, boolean)",
            "public final int getX()",
            "public final boolean isOk()",
            "public final int component1()",
            "public final boolean component2()",
            "public final Near copy(int, boolean)",
        ],
    );
}

#[test]
fn an_annotation_class_has_elements_and_no_constructor() {
    let view = View::of(
        "
package p
annotation class Marker
annotation class Full(
    val value: String,
    val count: Int = 1,
    val names: Array<String> = [],
    val flags: BooleanArray,
    val level: Level,
    val nested: Marker,
    val all: Array<Marker>,
    vararg val rest: Int,
)
enum class Level { LOW }
",
    );
    view.assert_members("Marker", &[]);
    view.assert_members(
        "Full",
        &[
            "public abstract String value()",
            "public abstract int count()",
            "public abstract String[] names()",
            "public abstract boolean[] flags()",
            "public abstract Level level()",
            "public abstract Marker nested()",
            "public abstract Marker[] all()",
            "public abstract int[] rest()",
        ],
    );
}

/// A function's own `KClass` stays Kotlin's.
#[test]
fn an_annotation_holds_a_class_literal_as_a_java_class() {
    let view = View::of(
        "
package p
import kotlin.reflect.KClass
annotation class Types(
    val any: KClass<*>,
    val bounded: KClass<out Number>,
    val exact: KClass<Number>,
    val many: Array<KClass<*>>,
    val manyBounded: Array<KClass<out Number>>,
    vararg val rest: KClass<*>,
)
class Near { fun f(x: KClass<*>, y: KClass<out Number>) {} }
",
    );
    view.assert_members(
        "Types",
        &[
            "public abstract Class<?> any()",
            "public abstract Class<? extends Number> bounded()",
            "public abstract Class<Number> exact()",
            "public abstract Class<?>[] many()",
            "public abstract Class<? extends Number>[] manyBounded()",
            "public abstract Class<?>[] rest()",
        ],
    );
    view.assert_members(
        "Near",
        &[
            "public Near()",
            "public final void f(kotlin.reflect.KClass<?>, kotlin.reflect.KClass<? extends Number>)",
        ],
    );
}

#[test]
fn an_annotation_reads_a_class_literal_type_through_a_typealias() {
    let view = View::over_library(
        "
package p
import kotlin.reflect.KClass
typealias AnyClass = KClass<*>
typealias AnyClasses = Array<AnyClass>
annotation class Types(
    val direct: KClass<*>,
    val aliased: AnyClass,
    val many: Array<AnyClass>,
    val whole: AnyClasses,
)
",
    );
    view.assert_members(
        "Types",
        &[
            "public abstract Class<?> direct()",
            "public abstract Class<?> aliased()",
            "public abstract Class<?>[] many()",
            "public abstract Class<?>[] whole()",
        ],
    );
}

#[test]
fn nested_classes_see_the_class_parameters_only_when_inner() {
    let view = View::of(
        "
package p
class Outer<T> {
    class Nested<U>(u: U)
    inner class Inner { fun both(t: T) {} }
    interface Contract
    object Only
}
",
    );
    view.assert_members("Outer", &["public Outer()"]);
    view.assert_members("Outer.Nested", &["public Nested(U)"]);
    view.assert_members("Outer.Contract", &[]);
    view.assert_members(
        "Outer.Only",
        &["public static final Outer.Only INSTANCE", "private Only()"],
    );
}

#[test]
fn supertypes_hold_wildcards_below_their_own_arguments() {
    let view = View::of(
        "
package p
interface Source<out T>
interface Sink<in T>
interface Same<T>
open class Base<T>
interface First : Source<List<Number>>, Sink<List<Number>>, Same<Array<Number>>
abstract class Second : Base<List<Number>>(), (Number) -> List<Number>
abstract class Third<T> : java.util.AbstractList<Map<String, List<T>>>(), Comparable<Int>
interface Fourth : Source<List<String>>, Sink<Same<List<Number>>>
interface Fifth : Sink<@JvmSuppressWildcards List<Number>>, Same<suspend (Number) -> Number>
interface Sixth : Source<Nothing>, Same<Int>, Comparable<Any?>
",
    );
    view.assert_headers(&[
        ("First", "public interface First : Source<java.util.List<? extends Number>>, Sink<java.util.List<? extends Number>>, Same<Number[]>"),
        ("Second", "public abstract class Second : Base<java.util.List<? extends Number>>, kotlin.jvm.functions.Function1<Number, java.util.List<? extends Number>>"),
        ("Third", "public abstract class Third<T> : java.util.AbstractList<java.util.Map<String, ? extends java.util.List<? extends T>>>, Comparable<Integer>"),
        ("Fourth", "public interface Fourth : Source<java.util.List<? extends String>>, Sink<Same<java.util.List<? extends Number>>>"),
        ("Fifth", "public interface Fifth : Sink<java.util.List<Number>>, Same<kotlin.jvm.functions.Function2<? super Number, ? super kotlin.coroutines.Continuation<? super Number>, ? extends Object>>"),
        ("Sixth", "public interface Sixth : Source, Same<Integer>, Comparable<Object>"),
    ]);
}

#[test]
fn a_class_wide_suppression_leaves_supertypes_and_bounds() {
    let view = View::of(
        "
package p
interface Source<out T>
interface Same<T>
@JvmSuppressWildcards class Without<T : List<Number>, U : Source<List<Number>>> :
    Same<List<Number>>, Source<List<Number>>
@JvmSuppressWildcards(false) class With<T : List<Number>> : Same<List<Number>>
",
    );
    view.assert_headers(&[
        ("Without", "public final class Without<T extends java.util.List<? extends Number>, U extends Source<? extends java.util.List<? extends Number>>> : Same<java.util.List<? extends Number>>, Source<java.util.List<? extends Number>>"),
        ("With", "public final class With<T extends java.util.List<? extends Number>> : Same<java.util.List<? extends Number>>"),
    ]);
}

#[test]
fn a_class_declares_its_bounds_with_every_wildcard() {
    let view = View::of(
        "
package p
interface Same<T>
class Bounds<
    A : List<Number>, B : Comparable<B>, C : Any, D : Any?, E, F : String,
    G : Int, H : Comparable<List<Number>>, I : MutableList<List<Number>>,
    J : (Number) -> Number, K : Same<in Number>, L : Same<@JvmSuppressWildcards List<Number>>,
>
class Several<T, U> where T : CharSequence, T : Comparable<T>, U : T
",
    );
    view.assert_headers(&[
        ("Bounds", "public final class Bounds<A extends java.util.List<? extends Number>, B extends Comparable<? super B>, C, D, E, F extends String, G extends Integer, H extends Comparable<? super java.util.List<? extends Number>>, I extends java.util.List<java.util.List<? extends Number>>, J extends kotlin.jvm.functions.Function1<? super Number, ? extends Number>, K extends Same<? super Number>, L extends Same<java.util.List<Number>>>"),
        ("Several", "public final class Several<T extends CharSequence & Comparable<? super T>, U extends T>"),
    ]);
}

#[test]
fn modifiers_of_a_class_are_the_jvms() {
    let view = View::of(
        "
package p
class Final
open class Open
abstract class Abstract
interface Contract
fun interface Single { fun run() }
internal class Module
private class File
private interface FileContract
object Only
sealed class Sealed
",
    );
    view.assert_headers(&[
        ("Final", "public final class Final"),
        ("Open", "public class Open"),
        ("Abstract", "public abstract class Abstract"),
        ("Contract", "public interface Contract"),
        ("Single", "public interface Single"),
        ("Module", "public final class Module"),
        ("File", "final class File"),
        ("FileContract", "interface FileContract"),
        ("Only", "public final class Only"),
        ("Sealed", "public abstract class Sealed"),
    ]);
}

/// The level hides members only.
#[test]
fn a_synthetic_class_is_none_of_a_deprecated_one() {
    let view = View::of(
        r#"
package p
@Deprecated("", level = DeprecationLevel.HIDDEN) class Hidden { fun f() {} }
"#,
    );
    view.assert_members("Hidden", &["public Hidden()", "public final void f()"]);
}
