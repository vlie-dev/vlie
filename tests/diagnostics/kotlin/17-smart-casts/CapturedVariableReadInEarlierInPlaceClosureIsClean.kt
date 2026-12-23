//! tests: K17005 read-in-in-place-closure
//! tests: K17006 read-in-in-place-closure
//! expect: none
class Box {
    val size: Int = 0
}

inline fun twice(block: () -> Unit) {
    block()
    block()
}

class Runner {
    inline fun each(block: () -> Unit) {
        block()
    }
}

// A lambda the callee runs in place, through a `callsInPlace` contract or an
// inlined parameter, cannot run after the later closure: a smart cast in it
// stays stable.
fun inPlaceBeforeClosure(p: Box?): Int {
    var x = p
    if (x != null) {
        run { println(x.size) }
        listOf(1, 2).forEach { println(x.size + it) }
        twice { println(x.size) }
        Runner().each { println(x.size) }
    }
    val reset = { x = null }
    reset()
    return 0
}

fun inPlaceImplicitInvoke(gp: (() -> Int)?): Int {
    var g = gp
    if (g != null) {
        run { println(g()) }
    }
    val reset = { g = null }
    reset()
    return 0
}
