//! tests: K21001 read-in-when-condition
fun uninitialized(n: Int): Int {
    val limit: Int
    return when (n) {
        0, limit -> 1
        // ^ K21001
        else -> 0
    }
}
