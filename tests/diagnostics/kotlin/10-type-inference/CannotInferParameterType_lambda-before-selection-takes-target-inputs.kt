//! tests: K10006 lambda-before-selection-takes-target-inputs
//! verdict: kotlinc 2.5.0 accept h=97b78717c3c8404e UNUSED_EXPRESSION@13:9 RETURN_VALUE_NOT_USED_COERCION@14:12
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
