//! expect: none
infix fun Int.to2(n: Int): Int = n

fun f(x: Int?) {
    if (x != null) {
        val r = x to2 1
    }
}
