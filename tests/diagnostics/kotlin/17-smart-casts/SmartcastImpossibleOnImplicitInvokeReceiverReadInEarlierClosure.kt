fun inEarlierLambda(gp: (() -> Int)?): Int {
    var g = gp
    if (g != null) {
        val call = { println(g()) }
                          // ^^^ K17006 read-in-earlier-closure
        val reset = { g = null }
        reset()
        call()
    }
    return 0
}

fun inEarlierLocalFunction(gp: (() -> Int)?): Int {
    var g = gp
    if (g != null) {
        fun call(): Int = g()
                       // ^^^ K17006 read-in-earlier-closure
        fun reset() {
            g = null
        }
        reset()
        return call()
    }
    return 0
}
