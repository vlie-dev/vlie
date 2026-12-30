//! verdict: kotlinc 2.5.0 accept h=cab6efd3d80e62cb WHEN_SUBJECT_CAN_BE_NULL_IN_JAVA@33:5 WHEN_SUBJECT_CAN_BE_NULL_IN_JAVA@42:5
//! expect: none
//! tests: K21001 java-exhaustive-when
// ===== file: p/Shape.java =====
package p;

public sealed interface Shape permits Shape.Circle, Shape.Rect {
    final class Circle implements Shape {}
    final class Rect implements Shape {}
}
// ===== file: p/JavaApi.java =====
package p;

public class JavaApi {
    public enum Mode { ON, OFF }
    public static Mode getMode() { return Mode.ON; }
    public static Shape getShape() { return new Shape.Circle(); }
}
// ===== file: classpath/lib/q/BinaryShape.java =====
package q;

public sealed interface BinaryShape permits BinaryShape.Circle, BinaryShape.Rect {
    final class Circle implements BinaryShape {}
    final class Rect implements BinaryShape {}
}
// ===== file: Main.kt =====
import p.JavaApi
import p.Shape
import q.BinaryShape

fun platformEnum(): Int {
    val result: Int
    when (JavaApi.getMode()) {
        JavaApi.Mode.ON -> result = 1
        JavaApi.Mode.OFF -> result = 2
    }
    return result
}

fun platformShape(): Int {
    val result: Int
    when (JavaApi.getShape()) {
        is Shape.Circle -> result = 1
        is Shape.Rect -> result = 2
    }
    return result
}

fun binaryShape(shape: BinaryShape): Int {
    val result: Int
    when (shape) {
        is BinaryShape.Circle -> result = 1
        is BinaryShape.Rect -> result = 2
    }
    return result
}
