//! language-version: 2.4
//! kotlin-compiler: 2.4.20
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2ef1dc860f51fe81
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

// ===== file: j/Areas.java =====
package j;

public class Areas {
    public static double of(Shape shape) { return shape.area(); }
}

// ===== file: k/Use.kt =====
package k

import j.Areas
import j.Shape

val shape: Shape = Shape { 1.0 }
val area = Areas.of { 1.0 }
