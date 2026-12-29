//! expect: none
//! tests: K01001 closed-headers
//! verdict: kotlinc 2.4.20 accept h=cb9194501438a18e
val t: (Int) = 1
class C(val a: Int)
var v: Int = 1
    set(value) { field = value }
fun f(a: Int, p: Pair<Int, Int>, c: Boolean) {
    when (a) { else -> {} }
    try {} catch (e: Exception) {}
    val (x, y) = p
    do {} while (c)
}
