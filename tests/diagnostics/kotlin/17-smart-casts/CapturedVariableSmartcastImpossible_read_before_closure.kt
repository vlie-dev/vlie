//! tests: K17005 read-before-closure
//! tests: K17006 read-before-closure
//! expect: none
class Box {
    val size: Int = 0
}

// A smart cast read before the first closure that reassigns the local stays
// stable: the closure cannot have run yet.
fun beforeLambda(p: Box?): Int {
    var x = p
    if (x != null) {
        println(x.size)
    }
    val reset = { x = null }
    reset()
    return 0
}

fun beforeLocalFunction(p: Box?): Int {
    var x = p
    if (x != null) {
        println(x.size)
    }
    fun reset() {
        x = null
    }
    reset()
    return 0
}

fun beforeAnonymousObject(p: Box?): Int {
    var x = p
    if (x != null) {
        println(x.size)
    }
    val reset = object : Runnable {
        override fun run() {
            x = null
        }
    }
    reset.run()
    return 0
}

fun beforeLocalClass(p: Box?): Int {
    var x = p
    if (x != null) {
        println(x.size)
    }
    class Reset {
        fun run() {
            x = null
        }
    }
    Reset().run()
    return 0
}

fun beforeImplicitInvoke(gp: (() -> Int)?): Int {
    var g = gp
    if (g != null) {
        println(g())
    }
    val reset = { g = null }
    reset()
    return 0
}
