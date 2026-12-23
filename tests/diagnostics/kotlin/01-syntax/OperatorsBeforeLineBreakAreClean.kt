//! expect: none
//! verdict: kotlinc 2.4.20 accept h=245cfd396e073f6d
fun equal(a: Int, b: Int): Boolean = a ==
    b

fun product(a: Int, b: Int): Int = a *
    b

fun until(a: Int, b: Int): IntRange = a..<
    b

fun fallback(a: Int?, b: Int): Int = a
    ?: b

fun both(a: Boolean, b: Boolean): Boolean = a
    && b
