//! verdict: kotlinc 2.4.20 accept h=1f5583fc35fc1fde
//! tests: K10001 call-to-an-overload-with-declared-type
//! expect: none
// Each implicit return calls an overload of its own name whose return type
// is declared. The overload with the omitted type is a candidate the call
// never chooses, so no implicit type depends on itself.
class C {
    fun f() = this.f(1)
    fun f(x: Int): Int = x

    fun g() = g("a")
    fun g(s: String): String = s
}

fun h() = h(1L)
fun h(x: Long): Long = x
