//! expect: none
//! verdict: kotlinc 2.4.20 accept h=d4ff223737b1878e
// ===== file: p/Pick.java =====
package p;

public class Pick {
    public static <A extends Comparable<A>> A select(A value) {
        return value;
    }

    public static <B extends Comparable<B>> B select(B value, B... extra) {
        return value;
    }
}
// ===== file: Use.kt =====
fun pickString(): String = p.Pick.select("a")
