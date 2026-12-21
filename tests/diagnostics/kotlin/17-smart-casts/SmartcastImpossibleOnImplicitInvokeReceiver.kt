fun f(gp: (() -> Int)?): Int {
    var g = gp
    val reset = { g = null }
    if (g != null) {
        return g()
            // ^^^ K17006
    }
    reset()
    return 0
}
