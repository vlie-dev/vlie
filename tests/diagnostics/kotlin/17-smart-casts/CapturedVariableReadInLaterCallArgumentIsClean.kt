//! tests: K17005 read-in-later-argument
//! expect: none
class Box {
    val size: Int = 0
}

fun use(reset: () -> Unit, n: Int): Int {
    reset()
    return n
}

// A call's lambda arguments are entered after its other arguments, so a read
// in a later argument comes before the closure.
fun f(p: Box?): Int {
    var x = p
    if (x != null) {
        return use({ x = null }, x.size)
    }
    return 0
}
