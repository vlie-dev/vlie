//! verdict: kotlinc 2.4.20 accept h=dd89b0dfe0b359be REDUNDANT_PROJECTION@6:58
//! tests: K11003 java-call-of-bounded-kotlin-generic-violates-bound
// ===== file: k/Util.kt =====
package k

fun <T> max(l: List<T>): T where T : Any, T : Comparable<in T> = l[0]
// ===== file: Use.java =====
// A Kotlin generic function, read through its Java projection, is inferred
// and bound-checked as the same declaration in Java source is.
import java.util.List;

class Use {
    void bound() {
        Object d = k.UtilKt.max(List.of(new Object())); //~ J10003 same-for-every-declaration-origin
    }
}
