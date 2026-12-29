//! tests: K08001 read-only-list
//! verdict: kotlinc 2.4.20 reject h=23a32cae8d57de13 INITIALIZER_TYPE_MISMATCH@6:31
// Java's `List` is both of Kotlin's lists, and Kotlin's two are different
// types.
fun lists(xs: List<Int>, m: MutableList<Int>, j: java.util.ArrayList<Int>) {
    val bad: MutableList<Int> = xs //~ K08001
    val a: List<Int> = m
    val b: MutableList<Int> = j
    val c: List<Int> = j
}
