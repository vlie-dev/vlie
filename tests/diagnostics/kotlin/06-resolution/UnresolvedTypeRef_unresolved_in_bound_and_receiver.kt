//! verdict: kotlinc 2.4.20 reject h=9d3159d58e876d85 UNRESOLVED_REFERENCE@5:5
//! tests: K06001 unresolved-in-bound-and-receiver
fun <T : Comparable<T>> sort(values: List<T>): List<T> = values

fun Cursor.advance(): Int = 1
 // ^^^^^^ K06001
