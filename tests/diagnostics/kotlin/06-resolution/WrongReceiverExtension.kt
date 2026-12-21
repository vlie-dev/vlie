class Reader
class Writer

val Writer.buffered: Int get() = 0

fun f(r: Reader): Int = r.buffered
                     // ^^^^^^^^^^ K06011
