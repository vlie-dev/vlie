//! expect: none
//! verdict: kotlinc 2.4.20 accept h=cd2481cec6d8321d
//! tests: K10003 nested-partial-call-beside-lambda
// Partially completed nested call arguments join phase-1 `UntilFirstLambda`
// solving so a trailing lambda beside them receives concrete parameter types.
class Box<T>(var value: T)
class Alpha {
    fun only(): Int = 1
}

fun <T> boxOf(x: T): Box<T> = Box(x)
fun <T, R> foo(b: Box<T>, f: (T) -> R): R = f(b.value)

fun test(a: Alpha, xs: List<Int>) {
    val r: Int = foo(boxOf(a)) { it.only() }.plus(1)
    val n: Int = xs.zip(listOf(1, 2)) { p, q -> p + q }.size
}
