//! tests: K06011 extension-property-losing-inferred-type
//! verdict: kotlinc 2.4.20 accept h=9fea74902e66a13a
//! expect: none
class Member {
    private val String.p: Int get() = 1
    private val Any.p get() = f()
    fun f() = "".p
}

val String.q: Int get() = 1
val Any.q get() = g()
fun g() = "".q

fun local() {
    class Local {
        val String.r: Int get() = 1
        val Any.r get() = h()
        fun h() = "".r
    }
}
