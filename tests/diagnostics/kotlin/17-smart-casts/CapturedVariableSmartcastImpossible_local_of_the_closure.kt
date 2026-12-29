//! tests: K17005 local-of-the-closure
//! expect: none
class Box {
    val size: Int = 0
}

// A `var` declared and reassigned entirely *inside* a lambda is the lambda's
// own local, not a capture of an enclosing binding — its own smart cast is
// unaffected.
fun f(p: Box?): Int {
    val run = {
        var x = p
        x = p
        if (x != null) {
            x.size
        } else {
            0
        }
    }
    return run()
}
