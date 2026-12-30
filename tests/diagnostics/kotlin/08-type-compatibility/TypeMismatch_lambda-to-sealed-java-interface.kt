//! tests: K08001 lambda-to-sealed-java-interface
//! verdict: kotlinc 2.5.0 reject h=e50c56acc9ffaf44 INITIALIZER_TYPE_MISMATCH@30:22
// ===== file: j/Shape.java =====
package j;

public sealed interface Shape permits Circle, Open {
    double area();
}

// ===== file: j/Circle.java =====
package j;

public final class Circle implements Shape {
    public double area() { return 1.0; }
}

// ===== file: j/Open.java =====
package j;

public non-sealed interface Open extends Shape {}

// ===== file: k/Use.kt =====
package k

import j.Open
import j.Shape

fun use() {
    val open: Open = { 1.0 }
    val shape: Shape = { 1.0 } //~ K08001 lambda-to-sealed-java-interface
}
