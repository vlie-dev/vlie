//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f6d95e5cc58f99ef
//! tests: K11003 captured-value-in-nested-class
open class Base
class Narrow : Base() { fun label() = "n" }
fun take(n: Narrow) {}
fun literal(d: Base): Runnable? {
    if (d !is Narrow) return null
    return object : Runnable {
        override fun run() { println(d.label()); take(d); val n: Narrow = d; println(n) }
    }
}
fun local(d: Base): Any? {
    if (d !is Narrow) return null
    class Local { fun run() { d.label() } }
    return Local()
}
fun nonNull(s: String?): Runnable? {
    if (s == null) return null
    return object : Runnable { override fun run() { println(s.length) } }
}
