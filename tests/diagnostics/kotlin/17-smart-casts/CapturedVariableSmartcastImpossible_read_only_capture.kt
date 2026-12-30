//! tests: K17005 read-only-capture
//! expect: none
class Box {
    val size: Int = 0
}

// A lambda that only reads a captured var (never reassigns it) does not make
// the var unstable — the smart cast still applies.
fun f(p: Box?): Int {
    var x = p
    val show = { x?.size ?: -1 }
    if (x != null) {
        return x.size
    }
    return show()
}
