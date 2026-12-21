//! expect: none
class Reader

val Reader.buffered: Int get() = 0

fun f(r: Reader): Int = r.buffered
