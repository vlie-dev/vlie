// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a projection reads from class files: value classes, variances,
//! finality and overridden members.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::View;

#[test]
fn a_compiled_value_class_is_unboxed() {
    let view = View::over_library(
        "
package p
import lib.*
import kotlin.time.Duration
class Use {
    fun parameters(a: lib.Id, b: lib.Name, c: lib.Nested) {}
    fun nullable(a: lib.Id?, b: lib.Name?, c: lib.Nested?) {}
    fun result(): lib.Id = TODO()
    fun generic(a: lib.Listed<Number>, b: lib.Bounded<String>, c: lib.Bounded<*>?) {}
    fun chained(a: lib.Chained<String, String>, b: lib.Chained<*, *>) {}
    fun standard(a: Duration, b: Duration?): Duration = a
    fun boxed(a: List<lib.Id>, b: List<Duration>) {}
    fun near(a: Int) {}
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void parameters-YIS5dAA(int, String, String)",
            "public final void nullable-AVdPeRs(lib.Id, String, String)",
            "public final int result-qps7pCM()",
            "public final void generic-6QdAcQg(java.util.List<? extends Number>, CharSequence, CharSequence)",
            "public final void chained-PDqNlWA(String, CharSequence)",
            "public final long standard-Rsxs6sk(long, kotlin.time.Duration)",
            "public final void boxed(java.util.List<lib.Id>, java.util.List<kotlin.time.Duration>)",
            "public final void near(int)",
        ],
    );
}

#[test]
fn compiled_variance_and_finality_decide_the_wildcards() {
    let view = View::over_library(
        "
package p
class Use {
    fun variance(a: lib.Out<Number>, b: lib.In<Number>, c: lib.Same<Number>) {}
    fun finality(a: List<lib.Final>, b: List<lib.Open>, c: List<lib.Id>) {}
    fun java(a: List<jlib.JavaFinal>, b: List<jlib.JavaOpen>, c: List<jlib.JavaSource<Number>>) {}
    fun projected(a: lib.Out<out Number>, b: lib.In<in Number>, c: lib.Same<in Number>) {}
    fun result(): lib.Out<lib.In<Number>> = TODO()
}
",
    );
    view.assert_members(
        "Use",
        &[
            "public Use()",
            "public final void variance(lib.Out<? extends Number>, lib.In<? super Number>, lib.Same<Number>)",
            "public final void finality(java.util.List<lib.Final>, java.util.List<? extends lib.Open>, java.util.List<lib.Id>)",
            "public final void java(java.util.List<jlib.JavaFinal>, java.util.List<? extends jlib.JavaOpen>, java.util.List<? extends jlib.JavaSource<Number>>)",
            "public final void projected(lib.Out<? extends Number>, lib.In<? super Number>, lib.Same<? super Number>)",
            "public final lib.Out<lib.In<Number>> result()",
        ],
    );
}

#[test]
fn an_override_reads_a_compiled_supertype() {
    let view = View::over_library(
        "
package p
class Use : lib.Numbers() {
    override fun number(): Int = 1
    override fun plain(): Int = 1
    override fun maybe(): Int = 1
    override val value: Int = 1
    override val same: Int = 1
    override fun <T : Number> bounded(x: T) {}
    override fun <T : CharSequence> bounded(x: T) {}
    override var family: Int = 2
    override var narrowed: Int = 2
}
",
    );
    view.assert_members(
        "Use",
        &[
            "private final int value",
            "private final int same",
            "private int family",
            "private int narrowed",
            "public Use()",
            "public Integer number()",
            "public int plain()",
            "public Integer maybe()",
            "public Integer getValue()",
            "public int getSame()",
            "protected <T extends Number> void bounded(T)",
            "public <T extends CharSequence> void bounded(T)",
            "protected int getFamily()",
            "protected void setFamily(int)",
            "public int getNarrowed()",
            "protected void setNarrowed(int)",
        ],
    );
}

#[test]
fn a_compiled_type_parameters_result_is_an_object() {
    let view = View::over_library(
        "
package p
class Ints : lib.Source<Int> {
    override fun get(): Int = 1
    override val value: Int = 1
    override fun plain(): Int = 1
}
class JavaInts : jlib.JavaSource<Int> {
    override fun get(): Int = 1
    override fun plain(): Int = 1
    override fun boxed(): Int = 1
}
class Ids : lib.Source<lib.Id> {
    override fun get(): lib.Id = TODO()
    override val value: lib.Id = TODO()
    override fun plain(): Int = 1
}
",
    );
    view.assert_members(
        "Ints",
        &[
            "private final int value",
            "public Ints()",
            "public Integer get()",
            "public Integer getValue()",
            "public int plain()",
        ],
    );
    view.assert_members(
        "JavaInts",
        &[
            "public JavaInts()",
            "public Integer get()",
            "public int plain()",
            "public Integer boxed()",
        ],
    );
    view.assert_members(
        "Ids",
        &[
            "private final int value",
            "public Ids()",
            "public int get-qps7pCM()",
            "public int getValue-qps7pCM()",
            "public int plain()",
        ],
    );
}
