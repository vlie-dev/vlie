class Box {
    val size: Int = 0
}

inline fun later(noinline block: () -> Unit): () -> Unit = block

// A closure that does not run in place can run after any write, so a smart
// cast inside it is unstable even when the reassigning closure comes later.
fun inEarlierLambda(p: Box?): Int {
    var x = p
    if (x != null) {
        val read = { x.size }
                  // ^ K17005 read-in-earlier-closure
        val reset = { x = null }
        reset()
        return read()
    }
    return 0
}

fun inEarlierLocalFunction(p: Box?): Int {
    var x = p
    if (x != null) {
        fun read(): Int = x.size
                       // ^ K17005 read-in-earlier-closure
        fun reset() {
            x = null
        }
        reset()
        return read()
    }
    return 0
}

fun beforeAnonymousObjectWrite(p: Box?): Int {
    var x = p
    if (x != null) {
        val read = { x.size }
                  // ^ K17005 read-in-earlier-closure
        val reset = object : Runnable {
            override fun run() {
                x = null
            }
        }
        reset.run()
        return read()
    }
    return 0
}

fun inNoinlineLambda(p: Box?): Int {
    var x = p
    if (x != null) {
        val read = later { println(x.size) }
                                // ^ K17005 read-in-earlier-closure
        val reset = { x = null }
        reset()
        read()
    }
    return 0
}
