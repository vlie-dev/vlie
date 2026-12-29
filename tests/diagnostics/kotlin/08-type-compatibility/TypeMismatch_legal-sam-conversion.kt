//! tests: K08001 legal-sam-conversion
//! verdict: kotlinc 2.4.20 accept h=040ef575e1b7c64e
//! expect: none
// ===== file: j/Shape.java =====
package j;

public sealed interface Shape permits Circle {
    double area();
}
// ===== file: j/Circle.java =====
package j;

public final class Circle implements Shape {
    public double area() { return 1.0; }
}
// ===== file: j/Job.java =====
package j;

public interface Job {
    void run();
}
// ===== file: j/IntOp.java =====
package j;

public interface IntOp {
    int apply(int x);
}
// ===== file: j/BoxedOp.java =====
package j;

public interface BoxedOp {
    Integer apply(Integer x);
}
// ===== file: j/Both.java =====
package j;

public interface Both {
    int apply(int x);
    Integer apply(Integer x);
}
// ===== file: j/ArrayOp.java =====
package j;

public interface ArrayOp {
    int apply(int[] values);
}
// ===== file: k/Use.kt =====
package k

import j.ArrayOp
import j.BoxedOp
import j.Both
import j.IntOp
import j.Job
import j.Shape
import java.util.Comparator
import java.util.function.IntUnaryOperator

// A Kotlin lambda converts to a `fun interface` and to any Java interface
// with one abstract method, a sealed one included.
fun interface Task {
    fun run()
}

interface Base {
    fun run()
}

fun interface InheritedTask : Base
fun interface JavaBackedTask : Job

interface Marker

interface KotlinIntOp {
    fun apply(x: Int): Int
}

fun interface MixedIntOp : KotlinIntOp, IntOp

fun interface SourceIntOp : IntOp {
    override fun apply(x: Int): Int
}

fun interface SecondIntOp : Marker, IntOp {
    override fun apply(x: Int): Int
}

fun interface SourceBoxedOp : BoxedOp {
    override fun apply(x: Int?): Int?
}

fun interface NonNullBoxedOp : BoxedOp {
    override fun apply(x: Int): Int
}

fun interface BothOp : Both {
    override fun apply(x: Int): Int
}

fun interface SourceArrayOp : ArrayOp {
    override fun apply(values: IntArray): Int
}

fun interface JdkOp : IntUnaryOperator {
    override fun applyAsInt(value: Int): Int
}

fun interface DefaultOp : IntUnaryOperator {
    override fun applyAsInt(value: Int): Int = value
    fun other(value: Int): Int
}

interface Gen<T> {
    fun take(x: T)
}
fun interface GenS : Gen<String>
fun interface RedeclaredGenS : Gen<String> {
    override fun take(x: String)
}

interface NullableGen<T> {
    fun take(x: T?): Int
}
fun interface NullableSub : NullableGen<Int> {
    override fun take(x: Int?): Int
}

interface DnnGen<T> {
    fun take(x: T & Any): Int
}
fun interface DnnSub : DnnGen<Int?> {
    override fun take(x: Int): Int
}

typealias MaybeInt = Int?
interface AliasBase {
    fun take(x: MaybeInt): Int
}
fun interface AliasSub : AliasBase {
    override fun take(x: Int?): Int
}

fun takeOp(op: SourceIntOp) = op.apply(1)

fun f() {
    val t: Task = { }
    val inherited: InheritedTask = { }
    val javaBacked: JavaBackedTask = { }
    val job: Job = { }
    val mixed: MixedIntOp = { x -> x + 1 }
    val source: SourceIntOp = { x -> x + 1 }
    val second: SecondIntOp = { x -> x + 1 }
    val boxed: SourceBoxedOp = { x: Int? -> x }
    val nonNullBoxed: NonNullBoxedOp = { x: Int -> x + 1 }
    val both: BothOp = { x -> x + 1 }
    val array: SourceArrayOp = { values: IntArray -> values.size }
    val jdk: JdkOp = { x: Int -> x + 1 }
    val defaultOp: DefaultOp = { x -> x + 1 }
    val generic: GenS = { s -> s.length }
    val redeclared: RedeclaredGenS = { s -> s.length }
    val nullable: NullableSub = { x -> x ?: 0 }
    val dnn: DnnSub = { x -> x + 1 }
    val aliased: AliasSub = { x -> x ?: 0 }
    takeOp { x -> x + 1 }
    val r: Runnable = { }
    val c: Comparator<String> = { a: String, b: String -> a.length - b.length }
    val s: Shape = { 1.0 }
}
