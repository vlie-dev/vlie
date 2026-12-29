//! verdict: kotlinc 2.4.20 accept h=1c780313f685b160
//! tests: K10003 invoked-value-takes-its-function-type-result
//! expect: none
// Calling a value of a function type gives the function type's result: a
// local function, a lambda local, a parameter, a property, a capture in an
// object expression, and a function returning a function.
fun localFunction(): Int {
    fun f(): Int = 1
    val a: Int = f()
    return a
}
fun lambdaLocal(): Int { val g = { 1 }; val c: Int = g(); return c }
fun parameter(m: () -> Int): Int { val x: Int = m(); return x.plus(1) }
fun <T> generic(m: () -> T): T { val x: T = m(); return x }
fun withArgument(h: (Int) -> String): Int { val s: String = h(1); return s.length }
fun withReceiver(e: Int.() -> String): String { val q: String = e(1); return q }
fun curried(): Int {
    fun mk(): () -> Int = { 1 }
    val f: () -> Int = mk()
    return f()
}
class Holder(val p: () -> Int) { fun read(): Int { val e: Int = p(); return e } }
fun captured(m: () -> Int): Int {
    val o = object { fun z(): Int { val v: Int = m(); return v } }
    return o.z()
}
class Outer { class Nested(val p: () -> String) { fun read(): Int { val s: String = p(); return s.length } } }
