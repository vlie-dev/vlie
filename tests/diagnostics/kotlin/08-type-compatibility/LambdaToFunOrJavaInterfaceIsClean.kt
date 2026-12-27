//! verdict: kotlinc 2.4.20 accept h=3d3fa9726d1f01f9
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
// ===== file: k/Use.kt =====
package k

import j.Job
import j.Shape
import java.util.Comparator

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

fun f() {
    val t: Task = { }
    val inherited: InheritedTask = { }
    val javaBacked: JavaBackedTask = { }
    val job: Job = { }
    val r: Runnable = { }
    val c: Comparator<String> = { a: String, b: String -> a.length - b.length }
    val s: Shape = { 1.0 }
}
