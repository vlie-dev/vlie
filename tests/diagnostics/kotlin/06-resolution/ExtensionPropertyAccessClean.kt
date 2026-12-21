//! expect: none
class Box

val Box.size: Int get() = 0

fun f(b: Box): Int = b.size
