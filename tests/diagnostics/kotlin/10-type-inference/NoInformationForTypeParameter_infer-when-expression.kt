//! verdict: kotlinc 2.4.20 accept h=3366b9ff6558f411
//! tests: K10003 infer-when-expression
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
