// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The facade class that holds a Kotlin file's top-level declarations.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::View;

#[test]
fn top_level_declarations_are_static_members_of_the_facade() {
    let view = View::of(
        r#"
package p
fun plain() {}
internal fun module(x: Int) {}
private fun own() {}
fun String.extended(x: Int): List<Number> = TODO()
fun <T : Comparable<T>> generic(t: T): T = t
suspend fun waiting(): Int = 1
inline fun inlined(x: Int) {}
@JvmName("renamed") fun original() {}
class NotAMember
"#,
    );
    view.assert_members(
        "SampleKt",
        &[
            "public static final void plain()",
            "public static final void module(int)",
            "private static final void own()",
            "public static final java.util.List<Number> extended(String, int)",
            "public static final <T extends Comparable<? super T>> T generic(T)",
            "public static final Object waiting(kotlin.coroutines.Continuation<? super Integer>)",
            "public static final void inlined(int)",
            "public static final void renamed()",
        ],
    );
}

#[test]
fn top_level_properties_are_static_fields_and_accessors() {
    let view = View::of(
        "
package p
const val CONST: Int = 1
private const val PRIVATE: Int = 1
val read: Int = 1
var both: Int = 1
internal var module: Int = 1
var privateSet: Int = 1
    private set
private val own: Int = 1
val computed: Int get() = 1
@JvmField val exposed: Int = 1
@JvmField internal val moduleField: Int = 1
@JvmField var list: List<Number> = TODO()
lateinit var late: List<Number>
val <T> List<T>.head: T get() = TODO()
var String.extended: Int
    get() = 1
    set(v) {}
",
    );
    view.assert_members(
        "SampleKt",
        &[
            "public static final int CONST",
            "private static final int PRIVATE",
            "private static final int read",
            "private static int both",
            "private static int module",
            "private static int privateSet",
            "private static final int own",
            "public static final int exposed",
            "public static final int moduleField",
            "public static java.util.List<? extends Number> list",
            "public static java.util.List<? extends Number> late",
            "public static final int getRead()",
            "public static final int getBoth()",
            "public static final void setBoth(int)",
            "public static final int getModule()",
            "public static final void setModule(int)",
            "public static final int getPrivateSet()",
            "public static final int getComputed()",
            "public static final java.util.List<Number> getLate()",
            "public static final void setLate(java.util.List<? extends Number>)",
            "public static final <T> T getHead(java.util.List<? extends T>)",
            "public static final int getExtended(String)",
            "public static final void setExtended(String, int)",
        ],
    );
}

#[test]
fn top_level_overloads_are_static_and_final() {
    let view = View::of(
        r#"
package p
@JvmOverloads fun both(a: Int = 1, b: String = "") {}
@JvmOverloads internal fun module(a: Int = 1) {}
@JvmOverloads private fun own(a: Int = 1) {}
fun none(a: Int = 1) {}
"#,
    );
    view.assert_members(
        "SampleKt",
        &[
            "public static final void both(int, String)",
            "public static final void module(int)",
            "private static final void own(int)",
            "public static final void none(int)",
            "public static final void both(int)",
            "public static final void both()",
            "public static final void module()",
            "private static final void own()",
        ],
    );
}

#[test]
fn a_top_level_function_is_mangled_by_its_parameters_alone() {
    let view = View::of(
        r#"
package p
@JvmInline value class Id(val raw: Int)
fun takes(id: Id) {}
fun returns(): Id = Id(1)
fun Id.extended() {}
@JvmName("named") fun renamed(id: Id) {}
var wrapped: Id
    get() = Id(1)
    set(v) {}
@JvmOverloads fun some(a: Int, id: Id = Id(1)) {}
"#,
    );
    view.assert_members(
        "SampleKt",
        &[
            "public static final void takes-Bj0nuMk(int)",
            "public static final int returns()",
            "public static final void extended-Bj0nuMk(int)",
            "public static final void named(int)",
            "public static final int getWrapped()",
            "public static final void setWrapped-Bj0nuMk(int)",
            "public static final void some-z_-rXxE(int, int)",
            "public static final void some(int)",
        ],
    );
}

#[test]
fn hidden_top_level_declarations_are_not_members() {
    let view = View::of(
        r#"
package p
@JvmSynthetic fun synthetic() {}
@Deprecated("", level = DeprecationLevel.HIDDEN) fun old() {}
inline fun <reified T> reified() {}
fun near() {}
"#,
    );
    view.assert_members("SampleKt", &["public static final void near()"]);
}

#[test]
fn a_named_facade_holds_the_members() {
    let view = View::of(
        r#"
@file:JvmName("Renamed")
package p
fun f() {}
"#,
    );
    view.assert_members("Renamed", &["public static final void f()"]);
}
