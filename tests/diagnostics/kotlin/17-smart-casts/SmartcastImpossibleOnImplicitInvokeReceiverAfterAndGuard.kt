fun f(gp: (() -> Int)?, other: Boolean): Int {
    var g = gp
    val reset = { g = null }
    if (g != null && other) {
        return g()
            // ^^^ K17006
    }
    reset()
    return 0
}
