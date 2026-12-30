//! verdict: kotlinc 2.4.20 accept h=c36dc10d4bc6e585
//! tests: K06011 matching-receiver-extension
//! expect: none
class Reader

val Reader.buffered: Int get() = 0

fun f(r: Reader): Int = r.buffered
