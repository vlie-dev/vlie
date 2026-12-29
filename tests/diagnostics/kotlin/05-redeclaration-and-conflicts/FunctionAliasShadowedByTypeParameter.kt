//! expect: none
//! tests: K05003 distinct-overloads
//! verdict: kotlinc 2.4.20 accept h=5b04ead1cee2f2ea
class Ws

typealias T = (Ws) -> Unit

fun <T> f(x: T) {}
fun <T> f(x: (Ws) -> Unit) {}

class Outer {
    typealias U = (Ws) -> Unit

    fun <U> g(x: U) {}
    fun <U> g(x: (Ws) -> Unit) {}
}

class Box<`T`> {
    fun h(x: T) {}
    fun h(x: (Ws) -> Unit) {}
}
