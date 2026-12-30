fun f(gp: (() -> Int)?): Int {
    var g = gp
    fun reset() {
        g = null
    }
    if (g != null) {
        return g()
            // ^^^ K17006 local-function-write
    }
    reset()
    return 0
}
