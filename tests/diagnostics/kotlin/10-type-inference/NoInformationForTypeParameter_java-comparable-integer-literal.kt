//! tests: K10003 java-comparable-integer-literal
//! verdict: kotlinc 2.4.20 accept h=3cb77416fc5faabf
//! at: K46001@44:25 K46001@47:25
// Integer literal types reduce against Java `java.lang.Comparable<? super T>`
// bounds and approximate inside the solver to Int by default or to a fitting
// upper bound (Long, Byte) when present.

// ===== file: p/JavaBox.java =====
package p;

public class JavaBox<T extends Comparable<? super T>> {
    private final T value;

    public JavaBox(T value) {
        this.value = value;
    }

    public T getValue() {
        return value;
    }

    public static <T extends Comparable<? super T>> T pickMax(T a, T b) {
        return a.compareTo(b) >= 0 ? a : b;
    }
}

// ===== file: p/UseJavaBox.kt =====
package p

fun takeInt(x: Int) {}
fun takeLong(x: Long) {}
fun takeByte(x: Byte) {}

fun useJavaComparable() {
    val defaultBox = JavaBox(0)
    takeInt(defaultBox.value)

    val longBox: JavaBox<Long> = JavaBox(0)
    takeLong(longBox.value)

    val maxDefault = JavaBox.pickMax(1, 2)
    takeInt(maxDefault)

    val maxLong: Long = JavaBox.pickMax(1, 2)
    takeLong(maxLong)

    val maxByte: Byte = JavaBox.pickMax(1, 2)
    takeByte(maxByte)
}
