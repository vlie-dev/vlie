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
                 // ^^^^^^^^ K46001
    val b: String = J.grid()
                 // ^^^^^^^^ K46001
    val c: String = J.pair(1, 2)
                 // ^^^^^^^^^^^^ K46001
    val d: String = [1, 2, 3]
                 // ^^^^^^^^^ K08001
                 // ^^^^^^^^^ K27016
}
