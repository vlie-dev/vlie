//! tests: K06007 invoke-on-values
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=55accfac6c0ab9c8
// Calling a value calls its `invoke`: a member one, one of a function type, or an
// extension one, whether the value is a property, an extension property or a local.
class Inv { operator fun invoke(x: Int): String = "" }
operator fun Inv.invoke(s: String): Int = 1
class Host(val f: Inv, val g: (Int) -> String, val h: String.(Int) -> Int) {
    fun own(): String = f(1) + g(2)
    fun ownExt(): Int = f("x") + "a".h(1) + h("a", 1)
}
val String.callable: Inv get() = Inv()
val String.fn: () -> Int get() = { 1 }
fun use(host: Host, loc: Inv, lf: (Int) -> String) {
    val a: String = host.f(1)
    val b: String = host.g(1)
    val c: Int = host.f("x")
    val d: String = loc(1) + lf(1)
    val e: Int = loc("x")
    val f: String = "a".callable(1)
    val g: Int = "a".fn()
    val h: Int = with("a") { fn() + callable("x") }
    val i: Int = host.h("a", 1)
}
