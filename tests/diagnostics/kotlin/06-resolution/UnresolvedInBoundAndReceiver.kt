fun <T : Comparable<T>> sort(values: List<T>): List<T> = values

fun Cursor.advance(): Int = 1
 // ^^^^^^ K06001
