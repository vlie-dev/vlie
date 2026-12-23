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
// ===== file: k/Use.kt =====
package k

import j.Shape
import java.util.Comparator

// A Kotlin lambda converts to a `fun interface` and to any Java interface
// with one abstract method, a sealed one included.
fun interface Task {
    fun run()
}

fun f() {
    val t: Task = { }
    val r: Runnable = { }
    val c: Comparator<String> = { a: String, b: String -> a.length - b.length }
    val s: Shape = { 1.0 }
}
