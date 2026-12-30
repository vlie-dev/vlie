//! tests: K08001 lambda-to-sealed-java-interface-language-21
//! language-version: 2.1
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=7ad4c242ad86bc1d
// ===== file: j/Shape.java =====
package j;

public sealed interface Shape permits Circle, Open {
    double area();
}

// ===== file: j/Circle.java =====
package j;

public final class Circle implements Shape {
    public double area() { return 1.0; }

    public static void take(Shape shape) {}
}

// ===== file: j/Open.java =====
package j;

public non-sealed interface Open extends Shape {}

// ===== file: k/Use.kt =====
package k

import j.Circle

fun use() {
    Circle.take { 1.0 }
}
