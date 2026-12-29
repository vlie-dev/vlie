//! verdict: kotlinc 2.4.20 accept h=5c1ef8b484382c45
//! tests: K06012 callable-ref-to-class
//! expect: none
class Widget

fun f() {
    val ref = ::Widget
}
