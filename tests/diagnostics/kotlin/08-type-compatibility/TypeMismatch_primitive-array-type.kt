//! tests: K08001 primitive-array-type
//! verdict: kotlinc 2.4.20 reject h=5b54c432a50dd633 INITIALIZER_TYPE_MISMATCH@16:19 INITIALIZER_TYPE_MISMATCH@18:19 INITIALIZER_TYPE_MISMATCH@20:19 INITIALIZER_TYPE_MISMATCH@22:19 UNSUPPORTED_ARRAY_LITERAL_OUTSIDE_OF_ANNOTATION_ERROR@22:21 UNSUPPORTED_FEATURE@22:21
// ===== file: J.java =====
package t;

public class J {
    public static int[] ints() { return null; }
    public static int[][] grid() { return null; }
    public static <T> T[] pair(T a, T b) { return null; }
}

// ===== file: k.kt =====
package t

fun f() {
    val a: String = J.ints()
                 // ^^^^^^^^ K08001
    val b: String = J.grid()
                 // ^^^^^^^^ K08001
    val c: String = J.pair(1, 2)
                 // ^^^^^^^^^^^^ K08001
    val d: String = [1, 2, 3]
                 // ^^^^^^^^^ K08001
                 // ^^^^^^^^^ K27016
}
