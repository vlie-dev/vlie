//! verdict: kotlinc 2.4.20 accept h=7b57bd7d2b7bcac7
//! tests: K06011 extension-property-access
//! expect: none
class Box

val Box.size: Int get() = 0

fun f(b: Box): Int = b.size
