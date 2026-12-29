//! verdict: kotlinc 2.4.20 accept h=bb96f074e014f137
//! release: 11
//! expect: none
//! tests: K21001 exhaustive-when-assignment
// ===== file: classpath/lib/p/Closed.java =====
package p;

public abstract sealed class Closed permits Closed.A, Closed.B {
    public static final class A extends Closed {}
    public static final class B extends Closed {}
}
// ===== file: Main.kt =====
import p.Closed

fun binaryAssignment(o: Closed): Int {
    val result: Int
    when (o) {
        is Closed.A -> result = 1
        is Closed.B -> result = 2
    }
    return result
}
