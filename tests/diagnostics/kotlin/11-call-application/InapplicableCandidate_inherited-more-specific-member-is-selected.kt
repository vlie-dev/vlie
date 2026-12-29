//! verdict: kotlinc 2.4.20 accept h=1e52c64d268ac753
//! tests: K11003 inherited-more-specific-member-is-selected
//! expect: none
// A call through a receiver selects once among the members of the name the
// receiver's type has, its own and inherited ones together: `Base.f(String)`
// is more specific than `Derived.f(Any)` for a `String`, so `d.f("s")` is an
// `Int`, though `Derived` declares an applicable `f` itself.
open class Base {
    fun f(x: String): Int = 1
}

class Derived : Base() {
    fun f(x: Any): String = ""
}

fun use(d: Derived): Int {
    val r: Int = d.f("s")
    return r
}
