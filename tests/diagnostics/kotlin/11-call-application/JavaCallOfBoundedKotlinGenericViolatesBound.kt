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
