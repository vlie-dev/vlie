// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which overridden member gives an override that writes no visibility the one it has on the JVM.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::View;

#[test]
fn an_override_has_the_visibility_of_what_it_overrides() {
    let view = View::of(
        "
package p
open class A {
    protected open fun f() {}
    protected open val p: Int = 1
    open fun g() {}
    internal open fun h() {}
}
class B : A() {
    override fun f() {}
    override val p: Int = 2
    override fun g() {}
    override fun h() {}
}
",
    );
    view.assert_members(
        "B",
        &[
            "private final int p",
            "public B()",
            "protected void f()",
            "protected int getP()",
            "public void g()",
            "public void h$main()",
        ],
    );
}

#[test]
fn an_overloads_visibility_is_not_the_overrides() {
    let view = View::of(
        "
package p
open class A {
    protected open fun f(x: Int) {}
    open fun f(x: String) {}
    protected open fun f(x: Int, y: Int) {}
}
class B : A() {
    override fun f(x: Int) {}
    override fun f(x: String) {}
    override fun f(x: Int, y: Int) {}
}
",
    );
    view.assert_members(
        "B",
        &[
            "public B()",
            "protected void f(int)",
            "public void f(String)",
            "protected void f(int, int)",
        ],
    );
}

#[test]
fn the_widest_overridden_visibility_wins() {
    let view = View::of(
        "
package p
abstract class A { protected abstract fun f() }
interface I { fun f() }
abstract class B : A(), I { override fun f() {} }
abstract class C : A() { override fun f() {} }
class D : B() { override fun f() {} }
",
    );
    view.assert_members("B", &["public B()", "public void f()"]);
    view.assert_members("C", &["public C()", "protected void f()"]);
    view.assert_members("D", &["public D()", "public void f()"]);
}

#[test]
fn a_visibility_is_read_through_an_override_that_writes_none() {
    let view = View::of(
        "
package p
open class A { protected open fun f() {}; protected open val p: Int = 1 }
open class B : A() { override fun f() {}; override val p: Int = 2 }
open class C : B()
class D : C() { override fun f() {}; override val p: Int = 3 }
open class Widened : A() { public override fun f() {} }
class E : Widened() { override fun f() {} }
",
    );
    view.assert_members(
        "B",
        &[
            "private final int p",
            "public B()",
            "protected void f()",
            "protected int getP()",
        ],
    );
    view.assert_members(
        "D",
        &[
            "private final int p",
            "public D()",
            "protected void f()",
            "protected int getP()",
        ],
    );
    view.assert_members("E", &["public E()", "public void f()"]);
}

#[test]
fn a_setter_inherits_beside_its_getter() {
    let view = View::of(
        "
package p
open class A {
    open var open: Int = 1
        protected set
    protected open var family: Int = 1
    open val read: Int = 1
}
open class B : A() {
    override var open: Int = 2
    override var family: Int = 2
    override var read: Int = 2
}
class C : B() {
    override var open: Int = 3
    override var family: Int = 3
    override var read: Int = 3
}
",
    );
    view.assert_members(
        "B",
        &[
            "private int open",
            "private int family",
            "private int read",
            "public B()",
            "public int getOpen()",
            "protected void setOpen(int)",
            "protected int getFamily()",
            "protected void setFamily(int)",
            "public int getRead()",
            "public void setRead(int)",
        ],
    );
    view.assert_members(
        "C",
        &[
            "private int open",
            "private int family",
            "private int read",
            "public C()",
            "public int getOpen()",
            "protected void setOpen(int)",
            "protected int getFamily()",
            "protected void setFamily(int)",
            "public int getRead()",
            "public void setRead(int)",
        ],
    );
}

#[test]
fn a_written_property_visibility_leaves_the_setters_to_be_inherited() {
    let view = View::of(
        "
package p
open class A {
    protected open var v: Int = 1
    open var w: Int = 1
        protected set
}
open class B : A() {
    public override var v: Int = 2
    public override var w: Int = 2
}
class C : B() {
    override var v: Int = 3
    override var w: Int = 3
}
",
    );
    view.assert_members(
        "B",
        &[
            "private int v",
            "private int w",
            "public B()",
            "public int getV()",
            "public void setV(int)",
            "public int getW()",
            "public void setW(int)",
        ],
    );
    view.assert_members(
        "C",
        &[
            "private int v",
            "private int w",
            "public C()",
            "public int getV()",
            "public void setV(int)",
            "public int getW()",
            "public void setW(int)",
        ],
    );
}

#[test]
fn an_override_var_over_a_val_introduces_the_setter() {
    let view = View::of(
        "
package p
open class A { protected open val v: Int = 1; open val w: Int = 1 }
open class B : A() {
    override var v: Int = 2
    public override var w: Int = 2
}
class C : B() {
    override var v: Int = 3
    override var w: Int = 3
}
",
    );
    view.assert_members(
        "B",
        &[
            "private int v",
            "private int w",
            "public B()",
            "protected int getV()",
            "protected void setV(int)",
            "public int getW()",
            "public void setW(int)",
        ],
    );
    view.assert_members(
        "C",
        &[
            "private int v",
            "private int w",
            "public C()",
            "protected int getV()",
            "protected void setV(int)",
            "public int getW()",
            "public void setW(int)",
        ],
    );
}

#[test]
fn a_type_argument_is_put_into_the_overridden_signature() {
    let view = View::of(
        "
package p
open class A<T> {
    protected open fun f(x: T) {}
    open fun f(x: String) {}
    protected open fun g(x: List<T>) {}
    protected open fun array(x: Array<T>) {}
}
class Ints : A<Int>() { override fun f(x: Int) {}; override fun array(x: Array<Int>) {} }
class Lists : A<List<Number>>() { override fun f(x: List<Number>) {}; override fun g(x: List<List<Number>>) {} }
class Functions : A<(Int) -> Unit>() { override fun f(x: (Int) -> Unit) {} }
class Passed<U : Number> : A<U>() { override fun f(x: U) {} }
",
    );
    view.assert_members(
        "Ints",
        &[
            "public Ints()",
            "protected void f(int)",
            "protected void array(Integer[])",
        ],
    );
    view.assert_members(
        "Lists",
        &[
            "public Lists()",
            "protected void f(java.util.List<? extends Number>)",
            "protected void g(java.util.List<? extends java.util.List<? extends Number>>)",
        ],
    );
    view.assert_members(
        "Functions",
        &[
            "public Functions()",
            "protected void f(kotlin.jvm.functions.Function1<? super Integer, kotlin.Unit>)",
        ],
    );
    view.assert_members("Passed", &["public Passed()", "protected void f(U)"]);
}

#[test]
fn a_bound_erases_a_type_parameter_of_the_member() {
    let view = View::of(
        "
package p
open class A {
    protected open fun <T : Number> f(x: T) {}
    open fun <T : CharSequence> f(x: T) {}
    protected open fun <T : U, U : Number> chained(x: T) {}
    open fun <T> chained(x: T) {}
}
class B : A() {
    override fun <T : Number> f(x: T) {}
    override fun <S : CharSequence> f(x: S) {}
    override fun <T : U, U : Number> chained(x: T) {}
    override fun <T> chained(x: T) {}
}
",
    );
    view.assert_members(
        "B",
        &[
            "public B()",
            "protected <T extends Number> void f(T)",
            "public <S extends CharSequence> void f(S)",
            "protected <T extends U, U extends Number> void chained(T)",
            "public <T> void chained(T)",
        ],
    );
}

#[test]
fn an_extension_overrides_only_an_extension() {
    let view = View::of(
        "
package p
open class A {
    protected open fun String.f() {}
    open fun h(x: String) {}
    protected open val String.p: Int get() = 1
    open val p: Int = 1
    context(c: String) protected open fun g() {}
    open fun g() {}
}
class B : A() {
    override fun String.f() {}
    override fun h(x: String) {}
    override val String.p: Int get() = 2
    override val p: Int = 2
    context(c: String) override fun g() {}
    override fun g() {}
}
",
    );
    view.assert_members(
        "B",
        &[
            "private final int p",
            "public B()",
            "protected void f(String)",
            "public void h(String)",
            "protected int getP(String)",
            "public int getP()",
            "protected void g(String)",
            "public void g()",
        ],
    );
}

#[test]
fn a_suspend_function_overrides_only_a_suspend_one() {
    let view = View::of(
        "
package p
open class A {
    protected open suspend fun f(x: Int) {}
    open fun g(x: Int) {}
}
class B : A() { override suspend fun f(x: Int) {}; override fun g(x: Int) {} }
",
    );
    view.assert_members(
        "B",
        &[
            "public B()",
            "protected Object f(int, kotlin.coroutines.Continuation<? super kotlin.Unit>)",
            "public void g(int)",
        ],
    );
}

#[test]
fn every_shape_of_parameter_is_matched() {
    let view = View::of(
        "
package p
typealias Key = String
open class A {
    protected open fun primitives(a: Int, b: Long?, c: IntArray, d: Array<Int>) {}
    protected open fun trailing(vararg a: Int) {}
    protected open fun lists(a: List<Int>, b: Map.Entry<Int, Int>, c: MutableList<String>) {}
    protected open fun functions(a: () -> Unit, b: suspend (Int) -> Unit, c: Int.(String) -> Unit) {}
    protected open fun aliased(a: Key, b: Key?) {}
    protected open fun qualified(a: kotlin.String, b: java.io.File) {}
    protected open fun nested(a: Inner, b: A.Inner) {}
    protected open fun <T : Any> nonNull(a: T, b: T?) {}
    class Inner
}
class B : A() {
    override fun primitives(a: Int, b: Long?, c: IntArray, d: Array<Int>) {}
    override fun trailing(vararg a: Int) {}
    override fun lists(a: List<Int>, b: Map.Entry<Int, Int>, c: MutableList<String>) {}
    override fun functions(a: () -> Unit, b: suspend (Int) -> Unit, c: Int.(String) -> Unit) {}
    override fun aliased(a: String, b: String?) {}
    override fun qualified(a: String, b: java.io.File) {}
    override fun nested(a: A.Inner, b: Inner) {}
    override fun <T : Any> nonNull(a: T, b: T?) {}
}
",
    );
    view.assert_members(
        "B",
        &[
            "public B()",
            "protected void primitives(int, Long, int[], Integer[])",
            "protected void trailing(int...)",
            "protected void lists(java.util.List<Integer>, java.util.Map.Entry<Integer, Integer>, java.util.List<String>)",
            "protected void functions(kotlin.jvm.functions.Function0<kotlin.Unit>, kotlin.jvm.functions.Function2<? super Integer, ? super kotlin.coroutines.Continuation<? super kotlin.Unit>, ? extends Object>, kotlin.jvm.functions.Function2<? super Integer, ? super String, kotlin.Unit>)",
            "protected void aliased(String, String)",
            "protected void qualified(String, java.io.File)",
            "protected void nested(A.Inner, Inner)",
            "protected <T> void nonNull(T, T)",
        ],
    );
}

#[test]
fn a_builtin_bound_reads_as_its_java_class() {
    let view = View::of(
        "
package p
open class A {
    protected open fun <T : Enum<T>> enums(x: T) {}
    protected open fun clones(x: Cloneable) {}
    open fun enums(x: String) {}
}
class B : A() {
    override fun <T : Enum<T>> enums(x: T) {}
    override fun clones(x: kotlin.Cloneable) {}
    override fun enums(x: String) {}
}
",
    );
    view.assert_members(
        "B",
        &[
            "public B()",
            "protected <T extends Enum<T>> void enums(T)",
            "protected void clones(Cloneable)",
            "public void enums(String)",
        ],
    );
}

#[test]
fn an_import_tells_same_named_parameters_apart() {
    let view = View::among(
        &["
package q
class Item
open class A {
    protected open fun f(x: Item) {}
    open fun f(x: p.Item) {}
}
"],
        "
package p
class Item
class B : q.A() {
    override fun f(x: q.Item) {}
    override fun f(x: Item) {}
}
",
    );
    view.assert_members(
        "B",
        &[
            "public B()",
            "protected void f(q.Item)",
            "public void f(Item)",
        ],
    );
}

#[test]
fn an_inner_classs_overrides_see_the_outer_parameters() {
    let view = View::of(
        "
package p
open class Base<T> { protected open fun f(x: T) {}; open fun f(x: String) {} }
class Outer<T : Number> {
    inner class Inner : Base<T>() {
        override fun f(x: T) {}
        override fun f(x: String) {}
    }
}
",
    );
    view.assert_members(
        "Outer.Inner",
        &[
            "public Inner()",
            "protected void f(T)",
            "public void f(String)",
        ],
    );
}

#[test]
fn a_java_supertypes_method_is_matched_by_its_erasure() {
    let view = View::beside_java(
        &["
package p;
import java.util.*;
public abstract class Base<T> {
    protected abstract void plain(int x, String y);
    protected abstract void boxed(Integer x);
    protected abstract void generic(T x);
    protected abstract <U extends Number> void bounded(U x);
    protected abstract void arrays(int[] x, String[] y, int... z);
    protected abstract void entry(Map.Entry<String, String> x, List<String> y);
    protected abstract int getCount();
    protected abstract boolean isReady();
    public abstract void near(long x);
}
"],
        "
package p
class Impl : Base<Int>() {
    override fun plain(x: Int, y: String) {}
    override fun boxed(x: Int?) {}
    override fun generic(x: Int) {}
    override fun <U : Number> bounded(x: U) {}
    override fun arrays(x: IntArray, y: Array<String>, vararg z: Int) {}
    override fun entry(x: Map.Entry<String, String>, y: List<String>) {}
    override fun getCount(): Int = 1
    override fun isReady(): Boolean = true
    override fun near(x: Long) {}
}
",
    );
    view.assert_members(
        "Impl",
        &[
            "public Impl()",
            "protected void plain(int, String)",
            "protected void boxed(Integer)",
            "protected void generic(int)",
            "protected <U extends Number> void bounded(U)",
            "protected void arrays(int[], String[], int...)",
            "protected void entry(java.util.Map.Entry<String, String>, java.util.List<String>)",
            "protected int getCount()",
            "protected boolean isReady()",
            "public void near(long)",
        ],
    );
}

#[test]
fn a_java_private_or_static_method_is_not_overridden() {
    let view = View::beside_java(
        &["
package p;
public class Base {
    private void hidden() {}
    public static void shared() {}
    protected void open() {}
}
"],
        "
package p
interface I { fun hidden(); fun shared2() }
open class Impl : Base(), I {
    override fun hidden() {}
    override fun shared2() {}
    override fun open() {}
}
",
    );
    view.assert_members(
        "Impl",
        &[
            "public Impl()",
            "public void hidden()",
            "public void shared2()",
            "protected void open()",
        ],
    );
}

/// Java calls the same method through the supertype, where it returns an
/// object.
#[test]
fn an_override_of_a_generic_result_returns_a_box() {
    let view = View::of(
        "
package p
@JvmInline value class Id(val raw: Int)
interface Source<T> { fun get(): T; val p: T; fun both(): Int; suspend fun waiting(): T }
open class Numbers { open fun n(): Number = 1; open fun plain(): Int = 1; open fun maybe(): Int? = 1 }
class Ints : Source<Int>, Numbers() {
    override fun get(): Int = 1
    override val p: Int = 1
    override fun both(): Int = 1
    override fun n(): Int = 1
    override fun plain(): Int = 1
    override fun maybe(): Int = 1
    override suspend fun waiting(): Int = 1
}
open class Middle : Source<Int> { override fun get(): Int = 1; override val p: Int = 1; override fun both(): Int = 1; override suspend fun waiting(): Int = 1 }
class Leaf : Middle() { override fun get(): Int = 2; override val p: Int = 2; override fun both(): Int = 2 }
class Ids : Source<Id> { override fun get(): Id = Id(1); override val p: Id = Id(1); override fun both(): Int = 1; override suspend fun waiting(): Id = Id(1) }
class Order : Comparable<Order> { override fun compareTo(other: Order): Int = 1 }
",
    );
    view.assert_members(
        "Ints",
        &[
            "private final int p",
            "public Ints()",
            "public Integer get()",
            "public Integer getP()",
            "public int both()",
            "public Integer n()",
            "public int plain()",
            "public Integer maybe()",
            "public Object waiting(kotlin.coroutines.Continuation<? super Integer>)",
        ],
    );
    view.assert_members(
        "Leaf",
        &[
            "private final int p",
            "public Leaf()",
            "public Integer get()",
            "public Integer getP()",
            "public int both()",
        ],
    );
    view.assert_members(
        "Ids",
        &[
            "private final int p",
            "public Ids()",
            "public int get-wp5_61Y()",
            "public int getP-wp5_61Y()",
            "public int both()",
            "public Object waiting-3m3XUxs(kotlin.coroutines.Continuation<? super Id>)",
        ],
    );
    view.assert_members("Order", &["public Order()", "public int compareTo(Order)"]);
}

#[test]
fn a_java_generic_result_is_boxed_in_its_override() {
    let view = View::beside_java(
        &["
package p;
public interface Source<T> { T get(); int plain(); Integer boxed(); }
"],
        "
package p
class Impl : Source<Int> {
    override fun get(): Int = 1
    override fun plain(): Int = 1
    override fun boxed(): Int = 1
}
",
    );
    view.assert_members(
        "Impl",
        &[
            "public Impl()",
            "public Integer get()",
            "public int plain()",
            "public Integer boxed()",
        ],
    );
}

#[test]
fn an_accessor_body_leaves_the_visibilities_alone() {
    let view = View::of(
        "
package p
open class A {
    protected open var v: Int = 1
    open var w: Int = 1
        protected set
}
class Written : A() {
    public override var v: Int = 1
        set(x) { field = x }
    public override var w: Int = 1
        protected set(x) { field = x }
}
class Inherited : A() {
    override var v: Int = 2
        set(x) { field = x }
    override var w: Int = 2
        set(x) { field = x }
}
",
    );
    view.assert_members(
        "Written",
        &[
            "private int v",
            "private int w",
            "public Written()",
            "public int getV()",
            "public void setV(int)",
            "public int getW()",
            "protected void setW(int)",
        ],
    );
    view.assert_members(
        "Inherited",
        &[
            "private int v",
            "private int w",
            "public Inherited()",
            "protected int getV()",
            "protected void setV(int)",
            "public int getW()",
            "protected void setW(int)",
        ],
    );
}

#[test]
fn a_setter_inherits_from_setters_before_read_only_properties() {
    let view = View::of(
        "
package p
interface I { val w: Int }
open class A {
    open var w: Int = 1
        protected set
}
open class B : A(), I { override var w: Int = 1 }
class C : B() { override var w: Int = 1 }
class D : I { override var w: Int = 1 }
",
    );
    view.assert_members(
        "B",
        &[
            "private int w",
            "public B()",
            "public int getW()",
            "protected void setW(int)",
        ],
    );
    view.assert_members(
        "C",
        &[
            "private int w",
            "public C()",
            "public int getW()",
            "protected void setW(int)",
        ],
    );
    view.assert_members(
        "D",
        &[
            "private int w",
            "public D()",
            "public int getW()",
            "public void setW(int)",
        ],
    );
}

#[test]
fn a_lateinit_override_has_its_setters_visibility() {
    let view = View::of(
        r#"
package p
open class A { protected open lateinit var v: String; open val w: String = "" }
class B : A() {
    override lateinit var v: String
    override lateinit var w: String
}
"#,
    );
    view.assert_members(
        "B",
        &[
            "protected String v",
            "public String w",
            "public B()",
            "protected String getV()",
            "protected void setV(String)",
            "public String getW()",
            "public void setW(String)",
        ],
    );
}

/// The methods the compiler adds for what a read-only interface lacks aren't
/// projected.
#[test]
fn an_override_of_a_builtin_interface_returns_a_box() {
    let view = View::over_library(
        "
package p
class Numbers : Iterator<Int>, () -> Int, Comparable<Numbers> {
    override fun next(): Int = 1
    override fun hasNext(): Boolean = true
    override fun invoke(): Int = 1
    override fun compareTo(other: Numbers): Int = 1
}
class Pair : Map.Entry<Int, Int> {
    override val key: Int = 1
    override val value: Int get() = 2
}
",
    );
    view.assert_members(
        "Numbers",
        &[
            "public Numbers()",
            "public Integer next()",
            "public boolean hasNext()",
            "public Integer invoke()",
            "public int compareTo(Numbers)",
        ],
    );
    view.assert_members(
        "Pair",
        &[
            "private final int key",
            "public Pair()",
            "public Integer getKey()",
            "public Integer getValue()",
        ],
    );
}
