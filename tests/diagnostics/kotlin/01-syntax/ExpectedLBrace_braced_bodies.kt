//! expect: none
//! tests: K01006 braced-bodies
class A { init { } }
fun f(a: Int) {
    try { } finally { }
    when (a) { else -> { } }
}
