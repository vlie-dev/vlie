//! expect: none
//! tests: K01006 braced-bodies
//! verdict: kotlinc 2.4.20 accept h=13c63ed956081fad
class A { init { } }
fun f(a: Int) {
    try { } finally { }
    when (a) { else -> { } }
}
