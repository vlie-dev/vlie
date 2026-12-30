//! expect: none
//! tests: K01006 braced-bodies
//! verdict: kotlinc 2.5.0 accept h=13c63ed956081fad
class A { init { } }
fun f(a: Int) {
    try { } finally { }
    when (a) { else -> { } }
}
