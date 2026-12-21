//! expect: none
fun describeInt(n: Int): Int = when {
    n < 0 -> -1
    n > 0 -> 1
    else -> 0
}

fun describeWithSubject(n: Int): Int = when (n) {
    0 -> 0
    else -> 1
}
