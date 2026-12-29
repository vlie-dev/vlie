//! tests: K10006 lambda-before-selection-takes-target-inputs
//! verdict: kotlinc 2.4.20 accept h=97b78717c3c8404e
//! expect: none
class App { fun get() = "" }
fun f(init: App.() -> Unit) {}
fun f(n: Int, g: () -> Int) {}
fun <T : CharSequence> h(provider: () -> T) {}
fun h(init: (Int) -> Unit) {}
fun k(a: String, init: App.() -> Unit) {}
fun k(a: String, g: (Int, Int) -> Unit) {}
fun check() {
    f { get() }
    f { "value" }
    h { it + 1 }
    h { println(it) }
    k("") { get() }
    k("") { x, y -> println(x + y) }
    val x = 1
}
