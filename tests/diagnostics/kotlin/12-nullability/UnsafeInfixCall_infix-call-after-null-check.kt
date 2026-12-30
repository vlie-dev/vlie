//! verdict: kotlinc 2.5.0 accept h=8f2a685e45077977
//! tests: K12008 infix-call-after-null-check
//! expect: none
infix fun Int.to2(n: Int): Int = n

fun f(x: Int?) {
    if (x != null) {
        val r = x to2 1
    }
}
