//! verdict: kotlinc 2.4.20 reject h=5b54c432a50dd633 INITIALIZER_TYPE_MISMATCH@15:19 INITIALIZER_TYPE_MISMATCH@17:19 INITIALIZER_TYPE_MISMATCH@19:19 INITIALIZER_TYPE_MISMATCH@21:19 UNSUPPORTED_ARRAY_LITERAL_OUTSIDE_OF_ANNOTATION_ERROR@21:21 UNSUPPORTED_FEATURE@21:21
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
