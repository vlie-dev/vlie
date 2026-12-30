//! tests: K08001 local-function-result
//! verdict: kotlinc 2.4.20 reject h=e91ef7b9e6360bf2 INITIALIZER_TYPE_MISMATCH@7:21 INITIALIZER_TYPE_MISMATCH@15:21 INITIALIZER_TYPE_MISMATCH@17:25
// A local or anonymous function keeps its declared result and own name, so
// its body can call it and a call through it has the result's type.
fun recursive() {
    fun fact(n: Int): Int = if (n == 0) 1 else n * fact(n - 1)
    val bad: String = fact(3) //~ K08001
    val good: Int = fact(3)
    fun even(n: Int): Boolean { return n == 0 || even(n - 1) }
    val parity: Boolean = even(2)
}

fun values() {
    val f = fun(n: Int): Int { return n }
    val bad: String = f(1) //~ K08001
    val g = { n: Int -> n }
    val alsoBad: String = g(1) //~ K08001
    val good: Int = g(1)
}
