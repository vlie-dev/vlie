//! verdict: kotlinc 2.4.20 reject h=c145ae02ea6a2b3d UNRESOLVED_REFERENCE_WRONG_RECEIVER@8:27
//! tests: K06011 wrong-receiver-extension
class Reader
class Writer

val Writer.buffered: Int get() = 0

fun f(r: Reader): Int = r.buffered
                     // ^^^^^^^^^^ K06011
